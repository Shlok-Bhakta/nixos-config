// The GPU renderer: plays back recorded canvases (list.rs) with wgpu, onto
// a layer surface's swapchain or into an offscreen texture.
//
// A frame is planned first, then encoded: walking the list collects
// instances (one quad per dot, rect, glyph, texture...) into draws, renders
// layers that need their own texture (group opacity, subpixel moves, or a
// layer that stayed the same since last frame: cached and re-blitted), and
// packs every bloom of the target into an atlas: the dots drawn there, blurred
// across then down (separable Gaussian, the CPU's sigma), then laid over in
// the main pass at the bloom's strength. Everything goes out in one submit.
use super::list::{Cmd, Glyph, ListData};
use crate::ui::draw::Rgba;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

const SURFACE_FORMATS: [wgpu::TextureFormat; 2] = [wgpu::TextureFormat::Bgra8Unorm, wgpu::TextureFormat::Rgba8Unorm];
const LAYER: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// The blurred light: 8 bits, as the CPU's bloom sprites are.
const BLOOM_A: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
/// Between the two blur passes: kept fine, as the CPU keeps it in floats.
const BLOOM_B: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

const K_SOLID: u32 = 0;
const K_RRECT: u32 = 1;
const K_BORDER: u32 = 2;
const K_DOT: u32 = 3;
const K_DISK: u32 = 4;
const K_HALO: u32 = 5;
const K_TEX: u32 = 6;
const K_MASK: u32 = 7;
const K_CGLYPH: u32 = 8;
const K_BLUR: u32 = 9;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Inst {
    rect: [f32; 4],
    color: [f32; 4],
    a: [f32; 4],
    b: [f32; 4],
    kind: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Pipe {
    Over,
    Add,
    Replace,
}

thread_local! {
    static GPU: RefCell<Option<Gpu>> = const { RefCell::new(None) };
}

/// What frames cost, counted (DOTSHELL_STATS, DOTSHELL_BENCH).
#[derive(Default, Clone, Debug)]
pub struct Stats {
    pub frames: u64,
    pub passes: u64,
    pub draws: u64,
    pub inst: u64,
    /// Bytes through queue.write_buffer / write_texture, and how many calls.
    pub buf_bytes: u64,
    pub buf_writes: u64,
    pub tex_bytes: u64,
    pub tex_writes: u64,
    pub tex_new: u64,
    /// Nanoseconds: planning, encoding + submit, acquire, present.
    pub plan_ns: u64,
    pub encode_ns: u64,
    pub acquire_ns: u64,
    pub present_ns: u64,
    /// GPU time from timestamp queries (DOTSHELL_GPU_TIME), when supported.
    pub gpu_ns: u64,
    pub gpu_frames: u64,
}

impl Stats {
    pub fn line(&self) -> String {
        let n = self.frames.max(1) as f64;
        let ms = |v: u64| v as f64 / n / 1e6;
        let mut s = format!(
            "{} frames: {:.1} passes, {:.1} draws, {:.0} inst, {:.1} buf writes ({:.0} B), {:.2} tex writes ({:.0} B), {:.2} new tex; plan {:.3} ms, encode+submit {:.3} ms, acquire {:.3} ms, present {:.3} ms",
            self.frames,
            self.passes as f64 / n,
            self.draws as f64 / n,
            self.inst as f64 / n,
            self.buf_writes as f64 / n,
            self.buf_bytes as f64 / n,
            self.tex_writes as f64 / n,
            self.tex_bytes as f64 / n,
            self.tex_new as f64 / n,
            ms(self.plan_ns),
            ms(self.encode_ns),
            ms(self.acquire_ns),
            ms(self.present_ns),
        );
        if self.gpu_frames > 0 {
            s += &format!(", GPU {:.3} ms", self.gpu_ns as f64 / self.gpu_frames as f64 / 1e6);
        }
        s
    }
}

thread_local! {
    pub static STATS: RefCell<Stats> = RefCell::new(Stats::default());
}

fn stat(f: impl FnOnce(&mut Stats)) {
    STATS.with(|s| f(&mut s.borrow_mut()));
}

/// The counts so far, reset.
pub fn take_stats() -> Stats {
    STATS.with(|s| std::mem::take(&mut *s.borrow_mut()))
}

/// A texture and what draws from it.
struct Tex {
    uid: u64,
    tex: wgpu::Texture,
    view: wgpu::TextureView,
    w: u32,
    h: u32,
    /// Bind groups: nearest, smooth.
    bg: [wgpu::BindGroup; 2],
}

/// What a draw samples.
#[derive(Clone)]
enum Src {
    None,
    Tex(Rc<Tex>),
    /// The bloom atlas, after its blur (bound once its size is known).
    BloomA,
    BloomB,
}

impl Src {
    fn key(&self) -> u64 {
        match self {
            Src::None => 0,
            Src::Tex(t) => t.uid,
            Src::BloomA => 1,
            Src::BloomB => 2,
        }
    }
}

struct Draw {
    pipe: Pipe,
    src: Src,
    smooth: bool,
    clip: [i32; 4],
    start: u32,
    end: u32,
}

enum Target {
    View(wgpu::TextureView, wgpu::TextureFormat),
    BloomA,
    BloomB,
}

struct Pass {
    target: Target,
    size: (u32, u32),
    clear: Option<wgpu::Color>,
    draws: Vec<Draw>,
}

/// A bloom this frame draws: what it blurs, its size and sigma, and the
/// main-pass instances that lay it over (their source rects are set once it
/// has a place in the atlas).
struct BloomJob {
    key: u64,
    src: Rc<ListData>,
    w: u32,
    h: u32,
    sigma: f32,
    insts: Vec<u32>,
}

/// Blurred blooms kept in the atlas between frames, by what they show: a
/// bloom that did not change (a number's glow, breathing only in strength)
/// is laid over again without being drawn and blurred again.
#[derive(Default)]
struct BloomCache {
    shelves: Vec<(u32, u32, u32)>, // y, height, next x
    bottom: u32,
    at: HashMap<u64, [u32; 4]>,
}

const ATLAS_W: u32 = 1024;

impl BloomCache {
    fn place(&mut self, w: u32, h: u32, ah: u32) -> Option<(u32, u32)> {
        let w = w.min(ATLAS_W);
        for s in &mut self.shelves {
            if s.1 >= h && s.1 <= h + h / 2 + 4 && s.2 + w <= ATLAS_W {
                let at = (s.2, s.0);
                s.2 += w;
                return Some(at);
            }
        }
        if self.bottom + h > ah {
            return None;
        }
        let y = self.bottom;
        self.shelves.push((y, h, w));
        self.bottom += h;
        Some((0, y))
    }
}

/// Glyph bitmaps, shelf-packed; cleared whole when full (between frames).
struct Atlas {
    tex: Rc<Tex>,
    shelves: Vec<(u32, u32, u32)>,
    bottom: u32,
    at: HashMap<cosmic_text::CacheKey, [u32; 2]>,
}

impl Atlas {
    fn place(&mut self, w: u32, h: u32) -> Option<(u32, u32)> {
        let (aw, ah) = (self.tex.w, self.tex.h);
        let w1 = w + 1;
        for s in &mut self.shelves {
            if s.1 >= h && s.1 <= h + 4 && s.2 + w1 <= aw {
                let at = (s.2, s.0);
                s.2 += w1;
                return Some(at);
            }
        }
        if self.bottom + h + 1 > ah || w1 > aw {
            return None;
        }
        let y = self.bottom;
        self.shelves.push((y, h + 1, w1));
        self.bottom += h + 1;
        Some((0, y))
    }
}

struct Cached {
    gen: u64,
    tex: Rc<Tex>,
    /// The frame it was last drawn from, and when.
    used: u64,
    at: Instant,
}

pub struct Gpu {
    pub instance: wgpu::Instance,
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub info: String,
    module: wgpu::ShaderModule,
    globals_bgl: wgpu::BindGroupLayout,
    tex_bgl: wgpu::BindGroupLayout,
    layout: wgpu::PipelineLayout,
    pipes: HashMap<(Pipe, wgpu::TextureFormat), wgpu::RenderPipeline>,
    samplers: [wgpu::Sampler; 2],
    /// Bound where a draw samples nothing.
    dummy: Option<Rc<Tex>>,
    next_uid: u64,
    uniforms: Option<(wgpu::Buffer, u64)>,
    /// What the uniform buffer holds (it is only written when that changes).
    uni_last: Option<(wgpu::Buffer, Vec<u8>)>,
    belt: Option<wgpu::util::StagingBelt>,
    /// Last frame's plan, emptied, for its vectors' room.
    spare: Option<Frame>,
    globals_bg: Option<wgpu::BindGroup>,
    instances: Option<(wgpu::Buffer, u64)>,
    layers: HashMap<u64, Cached>,
    images: HashMap<u64, Cached>,
    masks: HashMap<u64, Cached>,
    pool: Vec<(Rc<Tex>, Instant)>,
    glyphs: Option<Atlas>,
    colors: Option<Atlas>,
    bloom: Option<(Rc<Tex>, Rc<Tex>)>,
    blooms: BloomCache,
    /// Layers drawn straight (not through a texture) last frame: one seen
    /// again unchanged gets a texture and is blitted from then on.
    seen: HashMap<u64, (u64, Instant)>,
    frame: u64,
    /// Something was drawn without a picture it needed (evicted): redraw.
    pub missing: bool,
}

// ---- set-up ------------------------------------------------------------------

/// The Wayland display behind the shell's connection, for wgpu (GLES needs it
/// up front; Vulkan takes it per surface).
#[derive(Debug, Clone, Copy)]
pub struct Display(pub *mut std::ffi::c_void);
unsafe impl Send for Display {}
unsafe impl Sync for Display {}

impl raw_window_handle::HasDisplayHandle for Display {
    fn display_handle(&self) -> Result<raw_window_handle::DisplayHandle<'_>, raw_window_handle::HandleError> {
        let p = std::ptr::NonNull::new(self.0).ok_or(raw_window_handle::HandleError::Unavailable)?;
        let raw = raw_window_handle::RawDisplayHandle::Wayland(raw_window_handle::WaylandDisplayHandle::new(p));
        Ok(unsafe { raw_window_handle::DisplayHandle::borrow_raw(raw) })
    }
}

fn instance(display: Option<Display>, backends: wgpu::Backends) -> wgpu::Instance {
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = backends;
    desc.flags = wgpu::InstanceFlags::empty();
    if let Some(d) = display {
        desc = desc.with_display_handle(Box::new(d));
    }
    wgpu::Instance::new(desc)
}

/// Brings the GPU up: the low-power adapter, Vulkan first, GL if there is no
/// Vulkan. `display` is the shell's Wayland connection (None offscreen).
pub fn init(display: Option<Display>) -> Result<String, String> {
    if let Some(info) = GPU.with(|g| g.borrow().as_ref().map(|g| g.info.clone())) {
        return Ok(info);
    }
    let force_gl = std::env::var("DOTSHELL_GPU_BACKEND").is_ok_and(|v| v.eq_ignore_ascii_case("gl"));
    let order: &[wgpu::Backends] = if force_gl { &[wgpu::Backends::GL] } else { &[wgpu::Backends::VULKAN, wgpu::Backends::GL] };
    let mut why = String::from("no adapter");
    for &b in order {
        let inst = instance(display, b);
        let opts = wgpu::RequestAdapterOptions { power_preference: wgpu::PowerPreference::LowPower, ..Default::default() };
        let adapter = match pollster::block_on(inst.request_adapter(&opts)) {
            Ok(a) => a,
            Err(e) => {
                why = format!("{b:?}: {e}");
                continue;
            }
        };
        let desc = wgpu::DeviceDescriptor {
            label: Some("dotshell"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::downlevel_webgl2_defaults().using_resolution(adapter.limits()),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            trace: wgpu::Trace::Off,
        };
        let (device, queue) = match pollster::block_on(adapter.request_device(&desc)) {
            Ok(d) => d,
            Err(e) => {
                why = format!("{b:?}: {e}");
                continue;
            }
        };
        let ai = adapter.get_info();
        let info = format!("{} ({:?}, {:?}, {})", ai.name, ai.backend, ai.device_type, ai.driver_info);
        let g = Gpu::new(inst, adapter, device, queue, info.clone());
        GPU.with(|c| *c.borrow_mut() = Some(g));
        return Ok(info);
    }
    Err(why)
}

/// For --shot: the GPU without a display.
pub fn init_headless() -> Result<(), String> {
    init(None).map(|info| eprintln!("dotshell: GPU renderer on {info}"))
}

/// Runs `f` with the GPU, if it is up.
pub fn with<R>(f: impl FnOnce(&mut Gpu) -> R) -> Option<R> {
    GPU.with(|g| g.borrow_mut().as_mut().map(f))
}

/// The Vulkan loader opens every installed ICD to enumerate devices and keeps
/// them mapped: lavapipe, nouveau, asahi, virtio... and lavapipe drags in
/// libLLVM (about 40 MiB resident here). Unless the user chose already, tell
/// it to load only the drivers for the GPUs this machine has. Must run before
/// any thread starts (it sets an environment variable). Apps the launcher
/// starts are Hyprland's children, so they never see it.
pub fn pick_drivers() {
    const SET: [&str; 4] = ["VK_LOADER_DRIVERS_SELECT", "VK_LOADER_DRIVERS_DISABLE", "VK_DRIVER_FILES", "VK_ICD_FILENAMES"];
    if super::wanted() == super::Backend::Cpu || SET.iter().any(|v| std::env::var_os(v).is_some()) {
        return;
    }
    let Ok(dir) = std::fs::read_dir("/sys/class/drm") else { return };
    let mut pats: Vec<&str> = vec![];
    for e in dir.flatten() {
        if !e.file_name().to_string_lossy().starts_with("renderD") {
            continue;
        }
        let vendor = std::fs::read_to_string(e.path().join("device/vendor")).unwrap_or_default();
        let p: &[&str] = match vendor.trim() {
            "0x8086" => &["*intel*"],
            "0x1002" => &["*radeon*"],
            "0x10de" => &["*nvidia*", "*nouveau*"],
            "0x1af4" => &["*virtio*"],
            // A GPU we can't name: leave the loader alone.
            _ => return,
        };
        pats.extend(p.iter().filter(|p| !pats.contains(p)).collect::<Vec<_>>());
    }
    if !pats.is_empty() {
        std::env::set_var("VK_LOADER_DRIVERS_SELECT", pats.join(","));
    }
}

/// Lets the GPU go (it could not draw to the screen after all).
pub fn shutdown() {
    GPU.with(|g| *g.borrow_mut() = None);
}

pub fn has_image(key: u64) -> bool {
    GPU.with(|g| g.borrow().as_ref().is_some_and(|g| g.images.contains_key(&key)))
}

impl Gpu {
    fn new(instance: wgpu::Instance, adapter: wgpu::Adapter, device: wgpu::Device, queue: wgpu::Queue, info: String) -> Gpu {
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("dotshell"), source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()) });
        let globals_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(16) },
                count: None,
            }],
        });
        let tex_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: None,
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Texture { sample_type: wgpu::TextureSampleType::Float { filterable: true }, view_dimension: wgpu::TextureViewDimension::D2, multisampled: false },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry { binding: 1, visibility: wgpu::ShaderStages::FRAGMENT, ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering), count: None },
            ],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: None, bind_group_layouts: &[Some(&globals_bgl), Some(&tex_bgl)], immediate_size: 0 });
        let sampler = |f: wgpu::FilterMode| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                address_mode_u: wgpu::AddressMode::ClampToEdge,
                address_mode_v: wgpu::AddressMode::ClampToEdge,
                mag_filter: f,
                min_filter: f,
                ..Default::default()
            })
        };
        let samplers = [sampler(wgpu::FilterMode::Nearest), sampler(wgpu::FilterMode::Linear)];
        let mut g = Gpu {
            instance,
            adapter,
            device,
            queue,
            info,
            module,
            globals_bgl,
            tex_bgl,
            layout,
            pipes: HashMap::new(),
            samplers,
            dummy: None,
            next_uid: 16,
            uniforms: None,
            uni_last: None,
            belt: None,
            spare: None,
            globals_bg: None,
            instances: None,
            layers: HashMap::new(),
            images: HashMap::new(),
            masks: HashMap::new(),
            pool: vec![],
            glyphs: None,
            colors: None,
            bloom: None,
            blooms: BloomCache::default(),
            seen: HashMap::new(),
            frame: 0,
            missing: false,
        };
        g.dummy = Some(g.texture(1, 1, LAYER, false));
        g
    }

    fn texture(&mut self, w: u32, h: u32, format: wgpu::TextureFormat, target: bool) -> Rc<Tex> {
        let mut usage = wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST;
        if target {
            usage |= wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        }
        stat(|s| s.tex_new += 1);
        let tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: None,
            size: wgpu::Extent3d { width: w.max(1), height: h.max(1), depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        });
        let view = tex.create_view(&Default::default());
        let bg = |s: &wgpu::Sampler| {
            self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.tex_bgl,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }, wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(s) }],
            })
        };
        let bgs = [bg(&self.samplers[0]), bg(&self.samplers[1])];
        self.next_uid += 1;
        Rc::new(Tex { uid: self.next_uid, tex, view, w: w.max(1), h: h.max(1), bg: bgs })
    }

    fn pipeline(&mut self, pipe: Pipe, format: wgpu::TextureFormat) -> &wgpu::RenderPipeline {
        let (device, module, layout) = (&self.device, &self.module, &self.layout);
        self.pipes.entry((pipe, format)).or_insert_with(|| {
            let blend = match pipe {
                Pipe::Over => Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                Pipe::Add => Some(wgpu::BlendState {
                    color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                    alpha: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::One, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
                }),
                Pipe::Replace => None,
            };
            let attrs = wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4, 3 => Float32x4, 4 => Uint32];
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: None,
                layout: Some(layout),
                vertex: wgpu::VertexState {
                    module,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout { array_stride: std::mem::size_of::<Inst>() as u64, step_mode: wgpu::VertexStepMode::Instance, attributes: &attrs })],
                },
                primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, ..Default::default() },
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState { format, blend, write_mask: wgpu::ColorWrites::ALL })],
                }),
                multiview_mask: None,
                cache: None,
            })
        })
    }

    /// A render target from the pool (or a new one).
    fn target(&mut self, w: u32, h: u32) -> Rc<Tex> {
        if let Some(i) = self.pool.iter().position(|(t, _)| t.w == w && t.h == h) {
            return self.pool.swap_remove(i).0;
        }
        self.texture(w, h, LAYER, true)
    }

    fn upload(&mut self, w: u32, h: u32, format: wgpu::TextureFormat, data: &[u8], bpp: u32) -> Rc<Tex> {
        let t = self.texture(w, h, format, false);
        stat(|s| {
            s.tex_writes += 1;
            s.tex_bytes += data.len() as u64;
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &t.tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * bpp), rows_per_image: None },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        t
    }

    fn atlas(&mut self, colored: bool, side: u32) -> Atlas {
        let fmt = if colored { wgpu::TextureFormat::Rgba8Unorm } else { wgpu::TextureFormat::R8Unorm };
        Atlas { tex: self.texture(side, side, fmt, false), shelves: vec![], bottom: 0, at: HashMap::new() }
    }

    /// Where a glyph's bitmap is in its atlas, putting it there if needed.
    /// None: the atlas is full (the frame is planned again over a bigger one).
    fn glyph(&mut self, gl: &Glyph) -> Option<(Rc<Tex>, [u32; 2])> {
        let slot = if gl.colored { &mut self.colors } else { &mut self.glyphs };
        if slot.is_none() {
            let a = self.atlas(gl.colored, if gl.colored { 512 } else { 1024 });
            let slot = if gl.colored { &mut self.colors } else { &mut self.glyphs };
            *slot = Some(a);
        }
        let slot = if gl.colored { &mut self.colors } else { &mut self.glyphs };
        let atlas = slot.as_mut().unwrap();
        if let Some(p) = atlas.at.get(&gl.key) {
            return Some((atlas.tex.clone(), *p));
        }
        let data = gl.data.as_ref()?;
        let (x, y) = atlas.place(gl.w, gl.h)?;
        let bpp = if gl.colored { 4 } else { 1 };
        if data.len() < (gl.w * gl.h * bpp) as usize {
            return None;
        }
        stat(|s| {
            s.tex_writes += 1;
            s.tex_bytes += (gl.w * gl.h * bpp) as u64;
        });
        self.queue.write_texture(
            wgpu::TexelCopyTextureInfo { texture: &atlas.tex.tex, mip_level: 0, origin: wgpu::Origin3d { x, y, z: 0 }, aspect: wgpu::TextureAspect::All },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(gl.w * bpp), rows_per_image: None },
            wgpu::Extent3d { width: gl.w, height: gl.h, depth_or_array_layers: 1 },
        );
        atlas.at.insert(gl.key, [x, y]);
        Some((atlas.tex.clone(), [x, y]))
    }

    /// Lets go of what has not been drawn from lately (layers, kept for
    /// reuse a little while); `all` also drops what is only kept for speed
    /// (after a big surface closes).
    pub fn trim(&mut self, all: bool) {
        let now = Instant::now();
        let old = |at: Instant, s: u64| now.saturating_duration_since(at) > Duration::from_secs(s);
        let mut freed = vec![];
        self.layers.retain(|_, c| {
            let k = !old(c.at, 2) && !all;
            if !k {
                freed.push(c.tex.clone());
            }
            k
        });
        if !all {
            for t in freed {
                if self.pool.len() < 8 {
                    self.pool.push((t, now));
                }
            }
        }
        self.pool.retain(|(_, at)| !all && !old(*at, 2));
        self.seen.retain(|_, (_, at)| !old(*at, 2));
        self.masks.retain(|_, c| !old(c.at, if all { 2 } else { 60 }));
        if all {
            self.bloom = None;
            self.blooms = BloomCache::default();
            self.images.retain(|_, c| !old(c.at, 2));
            // Glyph atlases grow with what was shown: start small again.
            if self.glyphs.as_ref().is_some_and(|a| a.tex.w > 1024) {
                self.glyphs = None;
            }
            self.colors = None;
            self.instances = None;
            self.uniforms = None;
            self.uni_last = None;
            self.belt = None;
            self.spare = None;
            self.globals_bg = None;
        }
        let _ = self.device.poll(wgpu::PollType::Poll);
    }
}

// ---- planning --------------------------------------------------------------------

#[derive(Default)]
struct Frame {
    inst: Vec<Inst>,
    passes: Vec<Pass>,
    blooms: Vec<BloomJob>,
    /// Blooms placed in the atlas this frame (dropped if it is planned again).
    placed: Vec<u64>,
    /// A glyph atlas, or the bloom atlas, ran out of room.
    full: bool,
    bloom_full: bool,
}

/// A pass being built.
struct Build {
    draws: Vec<Draw>,
}

fn rgba(c: Rgba) -> [f32; 4] {
    [c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0, c.3]
}

fn isect(a: [i32; 4], b: [i32; 4]) -> [i32; 4] {
    [a[0].max(b[0]), a[1].max(b[1]), a[2].min(b[2]), a[3].min(b[3])]
}

impl Frame {
    fn push(&mut self, b: &mut Build, pipe: Pipe, src: Src, smooth: bool, clip: [i32; 4], i: Inst) {
        let n = self.inst.len() as u32;
        self.inst.push(i);
        if let Some(d) = b.draws.last_mut() {
            if d.pipe == pipe && d.src.key() == src.key() && d.smooth == smooth && d.clip == clip && d.end == n {
                d.end = n + 1;
                return;
            }
        }
        b.draws.push(Draw { pipe, src, smooth, clip, start: n, end: n + 1 });
    }
}

/// tiny-skia's draw_pixmap geometry: the source rect at (x, y), then `t`.
fn placed(t: &[f32; 6], x: f32, y: f32, w: f32, h: f32) -> [f32; 4] {
    let map = |px: f32, py: f32| (t[0] * px + t[2] * py + t[4], t[1] * px + t[3] * py + t[5]);
    let (ax, ay) = map(x, y);
    let (bx, by) = map(x + w, y + h);
    [ax.min(bx), ay.min(by), ax.max(bx), ay.max(by)]
}

fn plain(t: &[f32; 6]) -> bool {
    t[0] == 1.0 && t[1] == 0.0 && t[2] == 0.0 && t[3] == 1.0 && t[4].fract() == 0.0 && t[5].fract() == 0.0
}

impl Gpu {
    /// Plans `l` drawn into `target` (cleared first) as passes of `fr`.
    fn plan(&mut self, fr: &mut Frame, l: &Rc<ListData>, target: Target) {
        let mut b = Build { draws: vec![] };
        let full = [0, 0, l.w as i32, l.h as i32];
        let mut clear = Some(wgpu::Color::TRANSPARENT);
        if let Some(Cmd::Fill(c)) = l.cmds.first() {
            // A fill first is the clear colour (premultiplied).
            let a = c.3 as f64;
            clear = Some(wgpu::Color { r: c.0 as f64 / 255.0 * a, g: c.1 as f64 / 255.0 * a, b: c.2 as f64 / 255.0 * a, a });
        }
        let skip = usize::from(matches!(l.cmds.first(), Some(Cmd::Fill(_))));
        self.walk(fr, &mut b, l, skip, 0.0, 0.0, full, 0);
        fr.passes.push(Pass { target, size: (l.w, l.h), clear, draws: b.draws });
    }

    /// The frame's blooms: those the atlas still holds are laid over from
    /// there; the rest get a place, and three passes ahead of everything
    /// else draw their sources into it, blur across into B, then down back
    /// into A.
    fn plan_blooms(&mut self, fr: &mut Frame) {
        if fr.blooms.is_empty() {
            return;
        }
        let jobs = std::mem::take(&mut fr.blooms);
        if self.bloom.is_none() {
            let need = jobs.iter().map(|j| j.h).sum::<u32>().div_ceil(128).clamp(2, 32) * 128;
            let a = self.texture(ATLAS_W, need, BLOOM_A, true);
            let b = self.texture(ATLAS_W, need, BLOOM_B, true);
            self.bloom = Some((a, b));
        }
        let ah = self.bloom.as_ref().map_or(0, |(a, _)| a.h);
        let mut stamp = Build { draws: vec![] };
        let mut across = Build { draws: vec![] };
        let mut down = Build { draws: vec![] };
        for job in &jobs {
            let r = match self.blooms.at.get(&job.key) {
                Some(r) => *r,
                None => {
                    let Some((x, y)) = self.blooms.place(job.w, job.h, ah) else {
                        fr.bloom_full = true;
                        continue;
                    };
                    let r = [x, y, job.w, job.h];
                    let clip = [x as i32, y as i32, (x + job.w) as i32, (y + job.h) as i32];
                    let rect = [clip[0] as f32, clip[1] as f32, clip[2] as f32, clip[3] as f32];
                    // The region starts empty (the atlas is kept, not cleared).
                    fr.push(&mut stamp, Pipe::Replace, Src::None, false, clip, Inst { rect, kind: K_SOLID, ..Default::default() });
                    self.walk(fr, &mut stamp, &job.src, 0, x as f32, y as f32, clip, 1);
                    let rad = (job.sigma * 3.0).ceil();
                    for (b, axis, from) in [(&mut across, 0.0, Src::BloomA), (&mut down, 1.0, Src::BloomB)] {
                        let i = Inst { rect, color: [0.0; 4], a: [job.sigma, rad, axis, 0.0], b: rect, kind: K_BLUR };
                        fr.push(b, Pipe::Replace, from, false, clip, i);
                    }
                    self.blooms.at.insert(job.key, r);
                    fr.placed.push(job.key);
                    r
                }
            };
            for &i in &job.insts {
                fr.inst[i as usize].b = [r[0] as f32, r[1] as f32, (r[0] + r[2]) as f32, (r[1] + r[3]) as f32];
            }
        }
        if stamp.draws.is_empty() {
            return;
        }
        let size = (ATLAS_W, ah);
        let passes = [
            Pass { target: Target::BloomA, size, clear: None, draws: stamp.draws },
            Pass { target: Target::BloomB, size, clear: None, draws: across.draws },
            Pass { target: Target::BloomA, size, clear: None, draws: down.draws },
        ];
        fr.passes.splice(0..0, passes);
    }

    /// A layer's texture: cached if unchanged, else drawn now.
    fn layer_tex(&mut self, fr: &mut Frame, src: &Rc<ListData>, depth: u32) -> Rc<Tex> {
        if let Some(c) = self.layers.get_mut(&src.id) {
            if c.gen == src.gen {
                c.used = self.frame;
                c.at = Instant::now();
                return c.tex.clone();
            }
        }
        let tex = match self.layers.remove(&src.id) {
            Some(c) if c.tex.w == src.w && c.tex.h == src.h && c.used < self.frame => c.tex,
            Some(c) => {
                self.pool.push((c.tex, Instant::now()));
                self.target(src.w, src.h)
            }
            None => self.target(src.w, src.h),
        };
        if depth < 12 {
            self.plan(fr, src, Target::View(tex.view.clone(), LAYER));
        }
        self.layers.insert(src.id, Cached { gen: src.gen, tex: tex.clone(), used: self.frame, at: Instant::now() });
        tex
    }

    #[allow(clippy::too_many_arguments)]
    fn walk(&mut self, fr: &mut Frame, b: &mut Build, l: &ListData, from: usize, dx: f32, dy: f32, clip: [i32; 4], depth: u32) {
        if clip[0] >= clip[2] || clip[1] >= clip[3] {
            return;
        }
        for cmd in &l.cmds[from..] {
            match cmd {
                Cmd::Fill(c) => {
                    let rect = [clip[0] as f32, clip[1] as f32, clip[2] as f32, clip[3] as f32];
                    fr.push(b, Pipe::Over, Src::None, false, clip, Inst { rect, color: rgba(*c), kind: K_SOLID, ..Default::default() });
                }
                Cmd::Rect(r, c) => {
                    let rect = [r[0] as f32 + dx, r[1] as f32 + dy, (r[0] + r[2]) as f32 + dx, (r[1] + r[3]) as f32 + dy];
                    fr.push(b, Pipe::Over, Src::None, false, clip, Inst { rect, color: rgba(*c), kind: K_SOLID, ..Default::default() });
                }
                Cmd::RRect(r, c) | Cmd::Border(r, c) => {
                    let border = matches!(cmd, Cmd::Border(..));
                    let (x, y) = (r[0] + dx, r[1] + dy);
                    let e = if border { 1.5 } else { 1.0 };
                    let rect = [x - e, y - e, x + r[2] + e, y + r[3] + e];
                    let i = Inst { rect, color: rgba(*c), a: [x, y, r[2], r[3]], b: [r[4], 0.0, 0.0, 0.0], kind: if border { K_BORDER } else { K_RRECT } };
                    fr.push(b, Pipe::Over, Src::None, false, clip, i);
                }
                Cmd::Mask(m, c) => {
                    let tex = match self.masks.get_mut(&m.key) {
                        Some(e) => {
                            e.used = self.frame;
                            e.at = Instant::now();
                            e.tex.clone()
                        }
                        None => {
                            let t = self.upload(m.w, m.h, wgpu::TextureFormat::R8Unorm, &m.data, 1);
                            self.masks.insert(m.key, Cached { gen: 0, tex: t.clone(), used: self.frame, at: Instant::now() });
                            t
                        }
                    };
                    let (x, y) = (m.x as f32 + dx, m.y as f32 + dy);
                    let i = Inst { rect: [x, y, x + m.w as f32, y + m.h as f32], color: rgba(*c), b: [0.0, 0.0, m.w as f32, m.h as f32], kind: K_MASK, ..Default::default() };
                    fr.push(b, Pipe::Over, Src::Tex(tex), false, clip, i);
                }
                Cmd::Dots(cells, s, c) => {
                    let r = s / 2.0;
                    for &(x, y) in cells.iter() {
                        let (cx, cy) = (x + r + dx, y + r + dy);
                        let i = Inst { rect: [cx - r - 1.0, cy - r - 1.0, cx + r + 1.0, cy + r + 1.0], color: rgba(*c), a: [cx, cy, r, 0.0], kind: K_DOT, ..Default::default() };
                        fr.push(b, Pipe::Over, Src::None, false, clip, i);
                    }
                }
                Cmd::Disks(d) => {
                    for &(x, y, r, c) in d.iter() {
                        let (cx, cy) = (x + dx, y + dy);
                        let e = r + 1.0;
                        let i = Inst { rect: [cx - e, cy - e, cx + e, cy + e], color: rgba(c), a: [cx, cy, r, 0.0], kind: K_DISK, ..Default::default() };
                        fr.push(b, Pipe::Over, Src::None, false, clip, i);
                    }
                }
                Cmd::Halo { x, y, c, k, sigma } => {
                    let reach = (sigma * 2.6).ceil();
                    let (cx, cy) = (x + dx, y + dy);
                    let i = Inst {
                        rect: [cx - reach, cy - reach, cx + reach, cy + reach],
                        color: rgba(*c),
                        a: [cx, cy, 2.0 * sigma * sigma, reach * reach],
                        b: [*k, 0.0, 0.0, 0.0],
                        kind: K_HALO,
                    };
                    fr.push(b, Pipe::Add, Src::None, false, clip, i);
                }
                Cmd::Bloom { src, ox, oy, sigma, k } => {
                    if *k <= 0.01 {
                        continue;
                    }
                    let (w, h) = (src.w.min(ATLAS_W), src.h);
                    let key = {
                        use std::hash::{Hash, Hasher};
                        let mut hs = super::list::Quick::default();
                        (super::list::digest(src), sigma.to_bits(), w, h).hash(&mut hs);
                        hs.finish()
                    };
                    let (x, y) = (*ox as f32 + dx, *oy as f32 + dy);
                    let mut insts = vec![];
                    let mut left = *k;
                    while left > 0.01 {
                        // Its place in the atlas is filled in by plan_blooms.
                        let i = Inst { rect: [x, y, x + w as f32, y + h as f32], color: [left.min(1.0), 0.0, 0.0, 0.0], kind: K_TEX, ..Default::default() };
                        insts.push(fr.inst.len() as u32);
                        fr.push(b, Pipe::Over, Src::BloomA, false, clip, i);
                        left -= 1.0;
                    }
                    match fr.blooms.iter_mut().find(|j| j.key == key) {
                        Some(j) => j.insts.extend(insts),
                        None => fr.blooms.push(BloomJob { key, src: src.clone(), w, h, sigma: *sigma, insts }),
                    }
                }
                Cmd::Layer { src, x, y, t, opacity, smooth } => {
                    let r = placed(t, *x as f32, *y as f32, src.w as f32, src.h as f32);
                    let rect = [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
                    // Straight through when it can be (once): no texture, no pass.
                    let straight = plain(t) && *opacity >= 0.999 && !src.additive && depth < 12;
                    let again = self.seen.get(&src.id).is_some_and(|s| s.0 == src.gen) || self.layers.get(&src.id).is_some_and(|c| c.gen == src.gen);
                    if straight && !again {
                        self.seen.insert(src.id, (src.gen, Instant::now()));
                        let sub = isect(clip, [rect[0] as i32, rect[1] as i32, rect[2] as i32, rect[3] as i32]);
                        self.walk(fr, b, src, 0, rect[0], rect[1], sub, depth + 1);
                        continue;
                    }
                    let tex = self.layer_tex(fr, src, depth + 1);
                    let i = Inst { rect, color: [*opacity, 0.0, 0.0, 0.0], b: [0.0, 0.0, src.w as f32, src.h as f32], kind: K_TEX, ..Default::default() };
                    let smooth = *smooth && !plain(t);
                    fr.push(b, Pipe::Over, Src::Tex(tex), smooth, clip, i);
                }
                Cmd::Image { img, x, y, t, opacity, smooth, clip: rclip } => {
                    let tex = match self.images.get_mut(&img.key) {
                        Some(e) => {
                            e.used = self.frame;
                            e.at = Instant::now();
                            e.tex.clone()
                        }
                        None => match &img.data {
                            Some(p) => {
                                let t = self.upload(img.w, img.h, wgpu::TextureFormat::Rgba8Unorm, p.data(), 4);
                                self.images.insert(img.key, Cached { gen: 0, tex: t.clone(), used: self.frame, at: Instant::now() });
                                t
                            }
                            None => {
                                self.missing = true;
                                continue;
                            }
                        },
                    };
                    let r = placed(t, *x as f32, *y as f32, img.w as f32, img.h as f32);
                    let rect = [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
                    let (a, has) = match rclip {
                        Some(c) => ([c[0] + dx, c[1] + dy, c[2], c[3]], [c[4], 1.0]),
                        None => ([0.0; 4], [0.0, 0.0]),
                    };
                    let i = Inst { rect, color: [*opacity, has[0], has[1], 0.0], a, b: [0.0, 0.0, img.w as f32, img.h as f32], kind: K_TEX };
                    let smooth = *smooth && !plain(t);
                    fr.push(b, Pipe::Over, Src::Tex(tex), smooth, clip, i);
                }
                Cmd::Rows { src, x, rows } => {
                    let tex = self.layer_tex(fr, src, depth + 1);
                    let x0 = *x as f32 + dx;
                    for &(sr, dr, a) in rows.iter() {
                        let y = dr as f32 + dy;
                        let i = Inst {
                            rect: [x0, y, x0 + src.w as f32, y + 1.0],
                            color: [a, 0.0, 0.0, 0.0],
                            b: [0.0, sr as f32, src.w as f32, sr as f32 + 1.0],
                            kind: K_TEX,
                            ..Default::default()
                        };
                        fr.push(b, Pipe::Over, Src::Tex(tex.clone()), false, clip, i);
                    }
                }
                Cmd::Glyphs(gs) => {
                    for gl in gs.iter() {
                        let Some((tex, [ax, ay])) = self.glyph(gl) else {
                            fr.full = true;
                            continue;
                        };
                        let (x, y) = (gl.x as f32 + dx, gl.y as f32 + dy);
                        let c = gl.color;
                        let i = Inst {
                            rect: [x, y, x + gl.w as f32, y + gl.h as f32],
                            color: [c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, 1.0],
                            b: [ax as f32, ay as f32, (ax + gl.w) as f32, (ay + gl.h) as f32],
                            kind: if gl.colored { K_CGLYPH } else { K_MASK },
                            ..Default::default()
                        };
                        fr.push(b, Pipe::Over, Src::Tex(tex), false, clip, i);
                    }
                }
            }
        }
    }

    // ---- encoding ------------------------------------------------------------------

    /// Plans and draws `root` into `view`; returns false if it could not.
    fn draw(&mut self, root: &Rc<ListData>, view: wgpu::TextureView, format: wgpu::TextureFormat, extra: Option<(&wgpu::Texture, &wgpu::Buffer, u32)>) -> bool {
        self.frame += 1;
        let t0 = Instant::now();
        let mut fr = self.spare.take().unwrap_or_default();
        let mut tries = 0;
        loop {
            self.plan(&mut fr, root, Target::View(view.clone(), format));
            self.plan_blooms(&mut fr);
            if !(fr.full || fr.bloom_full) || tries == 2 {
                break;
            }
            tries += 1;
            if fr.full {
                // A glyph atlas filled up: start them over, bigger.
                let side = |a: &Option<Atlas>| a.as_ref().map_or(1024, |a| (a.tex.w * 2).min(4096));
                let (gs, cs) = (side(&self.glyphs), side(&self.colors));
                self.glyphs = Some(self.atlas(false, gs));
                self.colors = Some(self.atlas(true, cs));
            }
            if fr.bloom_full {
                // The bloom atlas filled up: start it over, taller.
                let h = self.bloom.as_ref().map_or(256, |(a, _)| (a.h * 2).min(4096));
                let a = self.texture(ATLAS_W, h, BLOOM_A, true);
                let b = self.texture(ATLAS_W, h, BLOOM_B, true);
                self.bloom = Some((a, b));
                self.blooms = BloomCache::default();
            }
            // What the failed plan drew (layers, bloom places) was never drawn.
            self.layers.retain(|_, c| c.used < self.frame);
            for k in &fr.placed {
                self.blooms.at.remove(k);
            }
            fr = Frame::default();
        }
        // Instances and one uniform slot per pass.
        let ib = std::mem::size_of::<Inst>() as u64 * fr.inst.len().max(1) as u64;
        if self.instances.as_ref().map_or(true, |(_, cap)| *cap < ib) {
            let cap = ib.next_power_of_two().max(64 * 1024);
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: cap, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.instances = Some((buf, cap));
        }
        let ub = 256 * fr.passes.len().max(1) as u64;
        if self.uniforms.as_ref().map_or(true, |(_, cap)| *cap < ub) {
            let cap = ub.next_power_of_two().max(4096);
            let buf = self.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: cap, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            self.globals_bg = Some(self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &self.globals_bgl,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buf, offset: 0, size: wgpu::BufferSize::new(16) }) }],
            }));
            self.uniforms = Some((buf, cap));
        }
        let bloom_size = self.bloom.as_ref().map(|(a, _)| (a.w, a.h)).unwrap_or((1, 1));
        let mut uni = vec![0u8; ub as usize];
        for (k, p) in fr.passes.iter().enumerate() {
            let size = match p.target {
                Target::View(..) => p.size,
                _ => bloom_size,
            };
            let v = [size.0 as f32, size.1 as f32, 0.0, 0.0];
            for (j, f) in v.iter().enumerate() {
                uni[k * 256 + j * 4..k * 256 + j * 4 + 4].copy_from_slice(&f.to_le_bytes());
            }
        }
        // The sizes rarely change: written only when they do.
        let (ubuf, _) = self.uniforms.as_ref().unwrap();
        let uni_new = self.uni_last.as_ref().map_or(true, |(b, last)| b != ubuf || *last != uni);
        if uni_new {
            self.queue.write_buffer(ubuf, 0, &uni);
            self.uni_last = Some((ubuf.clone(), uni));
        }
        let ibytes = (fr.inst.len() * std::mem::size_of::<Inst>()) as u64;
        stat(|s| {
            s.buf_writes += u64::from(uni_new) + u64::from(ibytes > 0);
            s.buf_bytes += ibytes + if uni_new { ub } else { 0 };
            s.frames += 1;
            s.passes += fr.passes.len() as u64;
            s.draws += fr.passes.iter().map(|p| p.draws.len() as u64).sum::<u64>();
            s.inst += fr.inst.len() as u64;
            s.plan_ns += t0.elapsed().as_nanos() as u64;
        });
        let t1 = Instant::now();
        let mut enc = self.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: None });
        // Instances go through the staging belt, copied inside this frame's
        // encoder: queue.write_buffer would make a staging buffer and a
        // command buffer of its own every frame.
        if let Some(size) = wgpu::BufferSize::new(ibytes) {
            let bytes = unsafe { std::slice::from_raw_parts(fr.inst.as_ptr() as *const u8, ibytes as usize) };
            let belt = self.belt.get_or_insert_with(|| wgpu::util::StagingBelt::new(self.device.clone(), 256 * 1024));
            belt.write_buffer(&mut enc, &self.instances.as_ref().unwrap().0, 0, size).copy_from_slice(bytes);
            belt.finish();
        }
        // Pipelines for every target format used.
        let mut wanted = vec![];
        for p in &fr.passes {
            let fmt = match &p.target {
                Target::View(_, f) => *f,
                Target::BloomA => BLOOM_A,
                Target::BloomB => BLOOM_B,
            };
            for d in &p.draws {
                wanted.push((d.pipe, fmt));
            }
        }
        for (pipe, fmt) in wanted {
            self.pipeline(pipe, fmt);
        }
        let globals = self.globals_bg.as_ref().unwrap();
        let ibuf = &self.instances.as_ref().unwrap().0;
        for (k, p) in fr.passes.iter().enumerate() {
            let (view, fmt, size) = match &p.target {
                Target::View(v, f) => (v.clone(), *f, p.size),
                Target::BloomA => {
                    let a = &self.bloom.as_ref().unwrap().0;
                    (a.view.clone(), BLOOM_A, (a.w, a.h))
                }
                Target::BloomB => {
                    let b = &self.bloom.as_ref().unwrap().1;
                    (b.view.clone(), BLOOM_B, (b.w, b.h))
                }
            };
            let load = match p.clear {
                Some(c) => wgpu::LoadOp::Clear(c),
                None => wgpu::LoadOp::Load,
            };
            let mut rp = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment { view: &view, depth_slice: None, resolve_target: None, ops: wgpu::Operations { load, store: wgpu::StoreOp::Store } })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            rp.set_bind_group(0, globals, &[(k * 256) as u32]);
            rp.set_vertex_buffer(0, ibuf.slice(..));
            let mut cur: Option<Pipe> = None;
            for d in &p.draws {
                let c = isect(d.clip, [0, 0, size.0 as i32, size.1 as i32]);
                if c[0] >= c[2] || c[1] >= c[3] {
                    continue;
                }
                if cur != Some(d.pipe) {
                    rp.set_pipeline(&self.pipes[&(d.pipe, fmt)]);
                    cur = Some(d.pipe);
                }
                let s = usize::from(d.smooth);
                let bg = match &d.src {
                    Src::None => &self.dummy.as_ref().unwrap().bg[0],
                    Src::Tex(t) => &t.bg[s],
                    Src::BloomA => &self.bloom.as_ref().unwrap().0.bg[s],
                    Src::BloomB => &self.bloom.as_ref().unwrap().1.bg[s],
                };
                rp.set_bind_group(1, bg, &[]);
                rp.set_scissor_rect(c[0] as u32, c[1] as u32, (c[2] - c[0]) as u32, (c[3] - c[1]) as u32);
                rp.draw(0..4, d.start..d.end);
            }
        }
        if let Some((tex, buf, bpr)) = extra {
            enc.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo { texture: tex, mip_level: 0, origin: wgpu::Origin3d::ZERO, aspect: wgpu::TextureAspect::All },
                wgpu::TexelCopyBufferInfo { buffer: buf, layout: wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: None } },
                wgpu::Extent3d { width: root.w, height: root.h, depth_or_array_layers: 1 },
            );
        }
        self.queue.submit([enc.finish()]);
        if let Some(b) = self.belt.as_mut() {
            b.recall();
        }
        // The frame's vectors are kept for the next one.
        fr.inst.clear();
        fr.passes.clear();
        fr.placed.clear();
        (fr.full, fr.bloom_full) = (false, false);
        self.spare = Some(fr);
        // Layers not used this frame go back to the pool (soon after, freed).
        self.trim(false);
        stat(|s| s.encode_ns += t1.elapsed().as_nanos() as u64);
        true
    }
}

// ---- offscreen (shots, bench) ---------------------------------------------------------

/// The list rendered offscreen and read back as a pixmap.
pub fn read_back(l: &super::list::List) -> Option<tiny_skia::Pixmap> {
    with(|g| {
        let (w, h) = (l.w(), l.h());
        let tex = g.texture(w, h, wgpu::TextureFormat::Rgba8Unorm, true);
        let bpr = (w * 4).div_ceil(256) * 256;
        let buf = g.device.create_buffer(&wgpu::BufferDescriptor { label: None, size: (bpr * h) as u64, usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ, mapped_at_creation: false });
        g.draw(&l.d, tex.view.clone(), wgpu::TextureFormat::Rgba8Unorm, Some((&tex.tex, &buf, bpr)));
        let slice = buf.slice(..);
        slice.map_async(wgpu::MapMode::Read, |_| {});
        g.device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        let data = slice.get_mapped_range().ok()?;
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            let s = (row * bpr) as usize;
            px.extend_from_slice(&data[s..s + (w * 4) as usize]);
        }
        drop(data);
        buf.unmap();
        // Premultiplied RGBA, as tiny-skia keeps it.
        for p in px.chunks_exact_mut(4) {
            p[0] = p[0].min(p[3]);
            p[1] = p[1].min(p[3]);
            p[2] = p[2].min(p[3]);
        }
        tiny_skia::Pixmap::from_vec(px, tiny_skia::IntSize::from_wh(w, h)?)
    })
    .flatten()
}

/// One frame offscreen, waited for (DOTSHELL_BENCH).
pub fn bench_frame(l: &super::list::List) {
    with(|g| {
        let tex = match g.layers.get(&u64::MAX) {
            Some(c) if c.tex.w == l.w() && c.tex.h == l.h() => c.tex.clone(),
            _ => g.texture(l.w(), l.h(), wgpu::TextureFormat::Rgba8Unorm, true),
        };
        g.draw(&l.d, tex.view.clone(), wgpu::TextureFormat::Rgba8Unorm, None);
        g.layers.insert(u64::MAX, Cached { gen: 0, tex, used: g.frame, at: Instant::now() });
        let _ = g.device.poll(wgpu::PollType::wait_indefinitely());
    });
}

// ---- on screen ------------------------------------------------------------------

/// A layer surface's swapchain.
pub struct Surface {
    surface: wgpu::Surface<'static>,
    config: Option<wgpu::SurfaceConfiguration>,
    format: wgpu::TextureFormat,
    alpha: wgpu::CompositeAlphaMode,
    mode: wgpu::PresentMode,
}

impl Surface {
    /// # Safety
    /// `display` and `surface` must outlive the returned Surface.
    pub unsafe fn new(display: *mut std::ffi::c_void, surface: *mut std::ffi::c_void) -> Result<Surface, String> {
        with(|g| {
            let d = std::ptr::NonNull::new(display).ok_or("no display")?;
            let s = std::ptr::NonNull::new(surface).ok_or("no surface")?;
            let target = wgpu::SurfaceTargetUnsafe::RawHandle {
                raw_display_handle: Some(raw_window_handle::RawDisplayHandle::Wayland(raw_window_handle::WaylandDisplayHandle::new(d))),
                raw_window_handle: raw_window_handle::RawWindowHandle::Wayland(raw_window_handle::WaylandWindowHandle::new(s)),
            };
            let surface = unsafe { g.instance.create_surface_unsafe(target) }.map_err(|e| e.to_string())?;
            let caps = surface.get_capabilities(&g.adapter);
            let format = SURFACE_FORMATS.iter().copied().find(|f| caps.formats.contains(f)).ok_or_else(|| format!("no plain 8-bit format in {:?}", caps.formats))?;
            // The bar and panels are see-through: premultiplied alpha or nothing
            // (wgpu's GL surfaces on Wayland only offer Opaque).
            let alpha = wgpu::CompositeAlphaMode::PreMultiplied;
            if !caps.alpha_modes.contains(&alpha) {
                return Err(format!("no premultiplied alpha (only {:?})", caps.alpha_modes));
            }
            // Never block in present: frames are paced by our own frame
            // callbacks, and FIFO waits for one forever on a surface the
            // compositor isn't repainting (an output that is off), which would
            // freeze the whole shell. GL on Wayland is FIFO only, so in practice
            // the GPU renderer means Vulkan; otherwise the CPU draws.
            let mode = [wgpu::PresentMode::Mailbox, wgpu::PresentMode::Immediate]
                .into_iter()
                .find(|m| caps.present_modes.contains(m))
                .ok_or_else(|| format!("presenting would block (only {:?})", caps.present_modes))?;
            Ok(Surface { surface, config: None, format, alpha, mode })
        })
        .unwrap_or_else(|| Err("no GPU".into()))
    }

    /// Present mode, format and alpha mode, for logs.
    pub fn describe(&self) -> String {
        format!("{:?}, {:?}, {:?}", self.mode, self.format, self.alpha)
    }

    /// Draws `l` and presents it (which commits the wl_surface).
    pub fn present(&mut self, l: &super::list::List) -> Result<(), String> {
        let (w, h) = (l.w(), l.h());
        with(|g| {
            if self.config.as_ref().map(|c| (c.width, c.height)) != Some((w, h)) {
                let c = wgpu::SurfaceConfiguration {
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    format: self.format,
                    color_space: Default::default(),
                    width: w,
                    height: h,
                    present_mode: self.mode,
                    desired_maximum_frame_latency: 1,
                    alpha_mode: self.alpha,
                    view_formats: vec![],
                };
                self.surface.configure(&g.device, &c);
                self.config = Some(c);
            }
            let mut tries = 0;
            let ta = Instant::now();
            let frame = loop {
                match self.surface.get_current_texture() {
                    wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => break f,
                    other => {
                        // Lost or outdated: configure again, once, now.
                        tries += 1;
                        if tries > 1 {
                            self.config = None;
                            return Err(format!("{other:?}"));
                        }
                        if let Some(c) = &self.config {
                            self.surface.configure(&g.device, c);
                        }
                    }
                }
            };
            stat(|s| s.acquire_ns += ta.elapsed().as_nanos() as u64);
            let view = frame.texture.create_view(&Default::default());
            g.draw(&l.d, view, self.format, None);
            let tp = Instant::now();
            g.queue.present(frame);
            stat(|s| s.present_ns += tp.elapsed().as_nanos() as u64);
            Ok(())
        })
        .unwrap_or_else(|| Err("no GPU".into()))
    }
}
