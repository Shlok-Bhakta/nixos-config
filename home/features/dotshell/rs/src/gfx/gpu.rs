// The GPU renderer: plays back recorded canvases (list.rs) on the GPU, onto
// a layer surface's swapchain or into an offscreen image (vk.rs does the
// Vulkan).
//
// A frame is planned first, then encoded: walking the list collects
// instances (one quad per dot, rect, glyph, texture...) into draws, renders
// layers that need their own texture (group opacity, subpixel moves, or a
// layer that stayed the same since last frame: cached and re-blitted), and
// packs blooms into an atlas they stay in while they don't change: new ones
// are drawn there and blurred across then down (separable Gaussian, the
// CPU's sigma) ahead of the main pass, which lays them over at the bloom's
// strength. A frame is one command buffer and one submit; on screen, with
// DOTSHELL_DAMAGE=1, the present names only the tiles that changed (damage.rs).
use super::damage::Damage;
use super::list::{Cmd, Glyph, ListData};
use super::vk::{self, Blend as Pipe, Tex, Vk};
use crate::ui::draw::Rgba;
use ash::vk as v;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::time::{Duration, Instant};

const LAYER: v::Format = v::Format::R8G8B8A8_UNORM;
/// The blurred light: 8 bits, as the CPU's bloom sprites are.
const BLOOM_A: v::Format = v::Format::R8G8B8A8_UNORM;
/// Between the two blur passes: kept fine, as the CPU keeps it in floats.
const BLOOM_B: v::Format = v::Format::R16G16B16A16_SFLOAT;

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

const _: () = assert!(std::mem::size_of::<Inst>() == vk::INST_SIZE as usize);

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
    /// Bytes written to buffers and textures, and how many writes.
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
    /// Presents that named what changed, and the pixels they named.
    pub damaged: u64,
    pub damage_px: u64,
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
        if self.damaged > 0 {
            s += &format!(", damage {:.0} px/present", self.damage_px as f64 / self.damaged as f64);
        }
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


/// What a draw samples.
#[derive(Clone)]
enum Src {
    None,
    Tex(Rc<Tex>),
    /// The bloom atlas (A: blurred; B: blurred across only).
    BloomA,
    BloomB,
}

impl Src {
    fn key(&self) -> u64 {
        match self {
            Src::None => 0,
            Src::Tex(t) => t.uid + 16,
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
    /// A texture (a layer, or an offscreen frame), sampled afterwards.
    Tex(Rc<Tex>),
    /// A swapchain image, presented afterwards.
    Out(vk::Target),
    BloomA,
    BloomB,
}

struct Pass {
    target: Target,
    size: (u32, u32),
    /// Premultiplied clear colour, or None to draw over what is there.
    clear: Option<[f32; 4]>,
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
    pub info: String,
    /// Bound where a draw samples nothing.
    dummy: Option<Rc<Tex>>,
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
    /// Last frame's plan, emptied, for its vectors' room.
    spare: Option<Frame>,
    /// When the caches were last looked over.
    trimmed: Instant,
    /// Something could not be made this frame (out of memory, a lost device).
    err: Option<String>,
    /// Something was drawn without a picture it needed (evicted): redraw.
    pub missing: bool,
    /// Last: dropped after every texture above.
    vk: Vk,
}

// ---- set-up ------------------------------------------------------------------

/// The Wayland display behind the shell's connection (a wl_display*).
#[derive(Debug, Clone, Copy)]
pub struct Display(pub *mut std::ffi::c_void);

/// Brings the GPU up: Vulkan 1.3 on the integrated GPU first. `display` is
/// the shell's Wayland connection (None offscreen).
pub fn init(display: Option<Display>) -> Result<String, String> {
    if let Some(info) = GPU.with(|g| g.borrow().as_ref().map(|g| g.info.clone())) {
        return Ok(info);
    }
    if std::env::var("DOTSHELL_GPU_BACKEND").is_ok_and(|v| !v.eq_ignore_ascii_case("vulkan")) {
        return Err("the GPU renderer is Vulkan only".into());
    }
    let vk = Vk::new(display.map(|d| d.0))?;
    let info = vk.info.clone();
    let mut g = Gpu {
        info: info.clone(),
        dummy: None,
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
        spare: None,
        trimmed: Instant::now(),
        err: None,
        missing: false,
        vk,
    };
    let d = g.texture(1, 1, LAYER, false);
    g.vk.clear(&d)?;
    g.dummy = Some(d);
    GPU.with(|c| *c.borrow_mut() = Some(g));
    Ok(info)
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
    fn texture(&mut self, w: u32, h: u32, format: v::Format, target: bool) -> Rc<Tex> {
        stat(|s| s.tex_new += 1);
        match self.vk.texture(w, h, format, target) {
            Ok(t) => t,
            Err(e) => {
                // Drawn with nothing in its place; the frame reports failure.
                self.err.get_or_insert(e);
                self.dummy.clone().expect("the dummy texture")
            }
        }
    }

    /// A render target from the pool (or a new one).
    fn target(&mut self, w: u32, h: u32) -> Rc<Tex> {
        if let Some(i) = self.pool.iter().position(|(t, _)| t.w == w && t.h == h) {
            return self.pool.swap_remove(i).0;
        }
        self.texture(w, h, LAYER, true)
    }

    fn upload(&mut self, w: u32, h: u32, format: v::Format, data: &[u8]) -> Rc<Tex> {
        let t = self.texture(w, h, format, false);
        stat(|s| {
            s.tex_writes += 1;
            s.tex_bytes += data.len() as u64;
        });
        if let Err(e) = self.vk.upload(&t, 0, 0, w, h, data) {
            self.err.get_or_insert(e);
        }
        t
    }

    /// The bloom atlas, `h` rows tall, empty.
    fn new_bloom(&mut self, h: u32) {
        let a = self.texture(ATLAS_W, h, BLOOM_A, true);
        let b = self.texture(ATLAS_W, h, BLOOM_B, true);
        for t in [&a, &b] {
            if let Err(e) = self.vk.clear(t) {
                self.err.get_or_insert(e);
            }
        }
        self.bloom = Some((a, b));
        self.blooms = BloomCache::default();
    }

    fn atlas(&mut self, colored: bool, side: u32) -> Atlas {
        let fmt = if colored { v::Format::R8G8B8A8_UNORM } else { v::Format::R8_UNORM };
        Atlas { tex: self.texture(side, side, fmt, false), shelves: vec![], bottom: 0, at: HashMap::new() }
    }

    /// Where a glyph's bitmap is in its atlas, putting it there if needed.
    /// None: the atlas is full (the frame is planned again over a bigger one).
    fn glyph(&mut self, gl: &Glyph) -> Option<(Rc<Tex>, [u32; 2])> {
        if (if gl.colored { &self.colors } else { &self.glyphs }).is_none() {
            let a = self.atlas(gl.colored, if gl.colored { 512 } else { 1024 });
            *(if gl.colored { &mut self.colors } else { &mut self.glyphs }) = Some(a);
        }
        let atlas = (if gl.colored { &mut self.colors } else { &mut self.glyphs }).as_mut().unwrap();
        if let Some(p) = atlas.at.get(&gl.key) {
            return Some((atlas.tex.clone(), *p));
        }
        let data = gl.data.as_ref()?;
        let (x, y) = atlas.place(gl.w, gl.h)?;
        let bpp = if gl.colored { 4 } else { 1 };
        if data.len() < (gl.w * gl.h * bpp) as usize {
            return None;
        }
        atlas.at.insert(gl.key, [x, y]);
        let tex = atlas.tex.clone();
        stat(|s| {
            s.tex_writes += 1;
            s.tex_bytes += (gl.w * gl.h * bpp) as u64;
        });
        if let Err(e) = self.vk.upload(&tex, x, y, gl.w, gl.h, &data[..(gl.w * gl.h * bpp) as usize]) {
            self.err.get_or_insert(e);
        }
        Some((tex, [x, y]))
    }

    pub fn forget(&mut self, key: u64) {
        self.images.remove(&key);
    }

    /// Lets go of what has not been drawn from lately (layers, kept for
    /// reuse a little while); `all` also drops what is only kept for speed
    /// (after a big surface closes).
    pub fn trim(&mut self, all: bool) {
        let now = Instant::now();
        self.trimmed = now;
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
            self.spare = None;
            self.vk.trim();
        }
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
        let mut clear = Some([0.0f32; 4]);
        if let Some(Cmd::Fill(c)) = l.cmds.first() {
            // A fill first is the clear colour (premultiplied).
            let a = c.3;
            clear = Some([c.0 as f32 / 255.0 * a, c.1 as f32 / 255.0 * a, c.2 as f32 / 255.0 * a, a]);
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
            self.new_bloom(need);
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
            self.plan(fr, src, Target::Tex(tex.clone()));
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
                            let t = self.upload(m.w, m.h, v::Format::R8_UNORM, &m.data);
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
                Cmd::Layer { src, x, y, t, opacity, smooth, clip: lclip } => {
                    let r = placed(t, *x as f32, *y as f32, src.w as f32, src.h as f32);
                    let rect = [r[0] + dx, r[1] + dy, r[2] + dx, r[3] + dy];
                    // Its own clip, in this list's pixels, within the one it is drawn under.
                    let clip = match lclip {
                        Some(c) => isect(clip, [c[0] + dx as i32, c[1] + dy as i32, c[2] + dx as i32, c[3] + dy as i32]),
                        None => clip,
                    };
                    if clip[0] >= clip[2] || clip[1] >= clip[3] {
                        continue;
                    }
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
                                let t = self.upload(img.w, img.h, v::Format::R8G8B8A8_UNORM, p.data());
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

    /// Plans and records `root` drawn into `out`, then submits it: waiting on
    /// and signalling `sync` (a swapchain image's acquire and present), and
    /// copying the result into a buffer after if `copy` says so.
    fn draw(&mut self, root: &Rc<ListData>, out: Target, sync: Option<(v::Semaphore, v::Semaphore)>, copy: Option<(&Rc<Tex>, v::Buffer)>) -> Result<(), String> {
        self.vk.begin()?;
        self.frame += 1;
        let t0 = Instant::now();
        let mut fr = self.spare.take().unwrap_or_default();
        let mut tries = 0;
        let out_size = (root.w, root.h);
        loop {
            let target = match &out {
                Target::Tex(t) => Target::Tex(t.clone()),
                Target::Out(t) => Target::Out(*t),
                _ => unreachable!(),
            };
            self.plan(&mut fr, root, target);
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
                self.new_bloom(h);
            }
            // What the failed plan drew (layers, bloom places) was never drawn.
            self.layers.retain(|_, c| c.used < self.frame);
            for k in &fr.placed {
                self.blooms.at.remove(k);
            }
            fr = Frame::default();
        }
        debug_assert_eq!(out_size, fr.passes.last().map_or(out_size, |p| p.size));
        let bytes = unsafe { std::slice::from_raw_parts(fr.inst.as_ptr() as *const u8, fr.inst.len() * std::mem::size_of::<Inst>()) };
        let ibuf = self.vk.instances(bytes)?;
        stat(|s| {
            s.buf_writes += u64::from(!bytes.is_empty());
            s.buf_bytes += bytes.len() as u64;
            s.frames += 1;
            s.passes += fr.passes.len() as u64;
            s.draws += fr.passes.iter().map(|p| p.draws.len() as u64).sum::<u64>();
            s.inst += fr.inst.len() as u64;
            s.plan_ns += t0.elapsed().as_nanos() as u64;
        });
        let t1 = Instant::now();
        let (bloom_a, bloom_b) = match &self.bloom {
            Some((a, b)) => (Some(a.clone()), Some(b.clone())),
            None => (None, None),
        };
        let dummy = self.dummy.clone().expect("the dummy texture");
        for p in &fr.passes {
            let (tex, t) = match &p.target {
                Target::Tex(t) => (Some(t), vk::Target { image: t.image, view: t.view, format: t.format, w: t.w, h: t.h }),
                Target::Out(t) => (None, *t),
                Target::BloomA | Target::BloomB => {
                    let t = if matches!(p.target, Target::BloomA) { bloom_a.as_ref() } else { bloom_b.as_ref() };
                    let t = t.expect("the bloom atlas");
                    (Some(t), vk::Target { image: t.image, view: t.view, format: t.format, w: t.w, h: t.h })
                }
            };
            let from = tex.map_or(v::ImageLayout::UNDEFINED, |t| t.layout.get());
            self.vk.begin_pass(t, from, p.clear, ibuf);
            let mut cur: Option<Pipe> = None;
            for d in &p.draws {
                let c = isect(d.clip, [0, 0, t.w as i32, t.h as i32]);
                if c[0] >= c[2] || c[1] >= c[3] {
                    continue;
                }
                if cur != Some(d.pipe) {
                    let pipe = self.vk.pipeline(d.pipe, t.format)?;
                    self.vk.bind(pipe);
                    cur = Some(d.pipe);
                }
                let s = usize::from(d.smooth);
                let set = match &d.src {
                    Src::None => dummy.sets[0],
                    Src::Tex(x) => x.sets[s],
                    Src::BloomA => bloom_a.as_ref().map_or(dummy.sets[0], |x| x.sets[s]),
                    Src::BloomB => bloom_b.as_ref().map_or(dummy.sets[0], |x| x.sets[s]),
                };
                self.vk.draw(set, c, d.start, d.end);
            }
            match tex {
                Some(x) => {
                    self.vk.end_pass(t.image, v::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
                    x.layout.set(v::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
                }
                None => self.vk.end_pass(t.image, v::ImageLayout::PRESENT_SRC_KHR),
            }
        }
        if let Some((tex, buf)) = copy {
            self.vk.copy_out(tex, buf);
        }
        let (wait, signal) = sync.map_or((None, None), |(a, b)| (Some(a), Some(b)));
        let r = self.vk.submit(wait, signal);
        // The frame's vectors are kept for the next one.
        fr.inst.clear();
        fr.passes.clear();
        fr.placed.clear();
        (fr.full, fr.bloom_full) = (false, false);
        self.spare = Some(fr);
        // Now and then: layers not drawn from lately go back to the pool
        // (soon after, freed).
        if self.trimmed.elapsed() > Duration::from_millis(500) {
            self.trim(false);
        }
        let gpu = self.vk.gpu_time();
        stat(|s| {
            s.encode_ns += t1.elapsed().as_nanos() as u64;
            s.gpu_frames += gpu.len() as u64;
            s.gpu_ns += gpu.iter().sum::<u64>();
        });
        if let Some(e) = self.err.take() {
            eprintln!("dotshell: GPU: {e}");
            self.missing = true;
        }
        r
    }
}

// ---- offscreen (shots, bench) ---------------------------------------------------------

/// The list rendered offscreen and read back as a pixmap.
pub fn read_back(l: &super::list::List) -> Option<tiny_skia::Pixmap> {
    with(|g| {
        let (w, h) = (l.w(), l.h());
        let tex = g.texture(w, h, LAYER, true);
        let buf = g.vk.buffer((w * h * 4) as u64, v::BufferUsageFlags::TRANSFER_DST).ok()?;
        g.draw(&l.d, Target::Tex(tex.clone()), None, Some((&tex, buf.buf))).ok()?;
        g.vk.wait();
        let mut px = unsafe { std::slice::from_raw_parts(buf.ptr, (w * h * 4) as usize) }.to_vec();
        drop(buf);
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
            _ => g.texture(l.w(), l.h(), LAYER, true),
        };
        if let Err(e) = g.draw(&l.d, Target::Tex(tex.clone()), None, None) {
            eprintln!("dotshell: bench frame: {e}");
        }
        g.layers.insert(u64::MAX, Cached { gen: 0, tex, used: g.frame, at: Instant::now() });
        g.vk.wait();
    });
}

// ---- on screen ------------------------------------------------------------------

/// A layer surface's swapchain.
pub struct Surface {
    swap: Option<vk::Swap>,
    damage: Damage,
    /// Configure again before the next frame (suboptimal, out of date, an error).
    redo: bool,
    /// Presents name what changed (DOTSHELL_DAMAGE=1). Off by default: on
    /// Hyprland 0.57 a dmabuf commit costs the compositor the same whatever
    /// it damages (measured), and hashing the frame for it is not free.
    damaged: bool,
}

impl Surface {
    /// # Safety
    /// `display` and `surface` must outlive the returned Surface.
    pub unsafe fn new(display: *mut std::ffi::c_void, surface: *mut std::ffi::c_void) -> Result<Surface, String> {
        if display.is_null() || surface.is_null() {
            return Err("no surface".into());
        }
        with(|g| {
            let swap = unsafe { g.vk.swap(display, surface) }?;
            let damaged = std::env::var("DOTSHELL_DAMAGE").is_ok_and(|v| v == "1");
            Ok(Surface { swap: Some(swap), damage: Damage::default(), redo: false, damaged })
        })
        .unwrap_or_else(|| Err("no GPU".into()))
    }

    /// Present mode, format and alpha mode, for logs.
    pub fn describe(&self) -> String {
        match &self.swap {
            Some(s) => {
                let inc = with(|g| g.vk.incremental).unwrap_or(false);
                format!("{:?}, {:?}, premultiplied{}", s.mode, s.format, if inc { ", incremental present" } else { "" })
            }
            None => "none".into(),
        }
    }

    /// Draws `l` and presents it (which commits the wl_surface), telling the
    /// compositor which parts changed.
    pub fn present(&mut self, l: &super::list::List) -> Result<(), String> {
        let (w, h) = (l.w(), l.h());
        let Some(swap) = self.swap.as_mut() else { return Err("no swapchain".into()) };
        with(|g| {
            if self.redo || !swap.configured() || (swap.w, swap.h) != (w, h) {
                self.redo = true;
                g.vk.configure(swap, w, h)?;
                self.redo = false;
            }
            g.vk.begin()?;
            let ta = Instant::now();
            let (i, sem) = match g.vk.acquire(swap) {
                Ok(x) => x,
                Err(None) => {
                    // Out of date: configure again, once, now.
                    self.redo = true;
                    g.vk.configure(swap, w, h)?;
                    match g.vk.acquire(swap) {
                        Ok(x) => {
                            self.redo = false;
                            x
                        }
                        Err(e) => return Err(e.unwrap_or_else(|| "out of date".into())),
                    }
                }
                Err(Some(e)) => {
                    self.redo = true;
                    return Err(e);
                }
            };
            stat(|s| s.acquire_ns += ta.elapsed().as_nanos() as u64);
            let changed = if self.damaged { self.damage.update(&l.d) } else { None };
            if let Err(e) = g.draw(&l.d, Target::Out(swap.target(i)), Some((sem, swap.done(i))), None) {
                // The acquire's semaphore may be left signalled: start over.
                self.redo = true;
                self.damage.reset();
                return Err(e);
            }
            let rects: Option<Vec<v::RectLayerKHR>> = match changed {
                _ if swap.stale => None,
                None => None,
                Some(r) if r.is_empty() => Some(vec![rect([0, 0, 1, 1])]),
                Some(r) => Some(r.into_iter().map(rect).collect()),
            };
            swap.stale = false;
            if let Some(r) = &rects {
                stat(|s| {
                    s.damaged += 1;
                    s.damage_px += r.iter().map(|r| (r.extent.width * r.extent.height) as u64).sum::<u64>();
                });
            }
            let tp = Instant::now();
            let fine = g.vk.present(swap, i, rects.as_deref());
            stat(|s| s.present_ns += tp.elapsed().as_nanos() as u64);
            if !fine? {
                self.redo = true;
                self.damage.reset();
            }
            Ok(())
        })
        .unwrap_or_else(|| Err("no GPU".into()))
    }
}

fn rect(r: [i32; 4]) -> v::RectLayerKHR {
    v::RectLayerKHR { offset: v::Offset2D { x: r[0], y: r[1] }, extent: v::Extent2D { width: r[2] as u32, height: r[3] as u32 }, layer: 0 }
}

impl Drop for Surface {
    fn drop(&mut self) {
        if let Some(s) = self.swap.take() {
            // Without the GPU (gone already) the swapchain is let go of with it.
            with(|g| g.vk.drop_swap(s));
        }
    }
}
