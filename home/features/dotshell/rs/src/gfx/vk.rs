// The GPU renderer's Vulkan, straight through ash: the device, textures,
// pipelines, one command buffer per frame, and swapchains. gpu.rs plans what
// a frame draws; this records it and hands it to the GPU.
//
// Kept small on purpose. A frame is one primary command buffer (reset with
// its pool, begun once), uploads recorded into it ahead of the passes,
// passes as dynamic rendering, the instances in a persistently mapped buffer,
// the target's size as push constants, and one submit. Two frames may be in
// flight; what is let go of while a frame may still use it waits in a grave
// until that frame's fence has signalled.
use ash::{khr, vk};
use std::cell::Cell;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;
use std::collections::HashMap;
use std::ffi::{c_void, CStr};
use std::rc::Rc;

/// Frames that may be in flight at once.
pub const FRAMES: usize = 2;

/// The shader, compiled from shader.wgsl by build.rs.
static SPIRV: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shader.spv"));

/// Bytes per instance (gpu.rs's Inst: four vec4s and a u32).
pub const INST_SIZE: u32 = 68;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Blend {
    Over,
    Add,
    Replace,
}

enum Dead {
    Image(vk::Image, vk::ImageView, vk::DeviceMemory, [vk::DescriptorSet; 2], vk::DescriptorPool),
    Buffer(vk::Buffer, vk::DeviceMemory),
}

// Statics, not thread-locals: textures can be dropped while the thread's
// locals are being torn down (the GPU itself is one), and these must outlive
// them. Only the shell's main thread uses the GPU.
/// Objects let go of with the frame they may last have been recorded in.
static GRAVE: Mutex<Vec<(u64, Dead)>> = Mutex::new(Vec::new());
/// The frame being recorded.
static NOW: AtomicU64 = AtomicU64::new(0);

fn bury(d: Dead) {
    GRAVE.lock().unwrap_or_else(|e| e.into_inner()).push((NOW.load(Ordering::Relaxed), d));
}

/// An image the shader can sample (and, for targets, draw into).
pub struct Tex {
    pub uid: u64,
    pub image: vk::Image,
    pub view: vk::ImageView,
    mem: vk::DeviceMemory,
    pub w: u32,
    pub h: u32,
    pub format: vk::Format,
    /// Descriptor sets: nearest, smooth sampling.
    pub sets: [vk::DescriptorSet; 2],
    pool: vk::DescriptorPool,
    pub layout: Cell<vk::ImageLayout>,
}

impl Drop for Tex {
    fn drop(&mut self) {
        bury(Dead::Image(self.image, self.view, self.mem, self.sets, self.pool));
    }
}

/// A host-visible buffer, mapped for good.
pub struct Buf {
    pub buf: vk::Buffer,
    mem: vk::DeviceMemory,
    pub ptr: *mut u8,
    pub size: u64,
}

impl Drop for Buf {
    fn drop(&mut self) {
        bury(Dead::Buffer(self.buf, self.mem));
    }
}

struct Slot {
    pool: vk::CommandPool,
    cmd: vk::CommandBuffer,
    fence: vk::Fence,
    /// The frame last submitted from this slot (0: none yet).
    frame: u64,
    inst: Option<Buf>,
    staging: Option<Buf>,
    staged: u64,
}

/// What a pass draws into.
#[derive(Clone, Copy)]
pub struct Target {
    pub image: vk::Image,
    pub view: vk::ImageView,
    pub format: vk::Format,
    pub w: u32,
    pub h: u32,
}

/// Sets a descriptor pool holds: two for each image.
const POOL_SETS: u32 = 256;

pub struct Vk {
    _entry: ash::Entry,
    instance: ash::Instance,
    pub pdev: vk::PhysicalDevice,
    pub device: ash::Device,
    pub queue: vk::Queue,
    qfam: u32,
    surface_i: Option<khr::surface::Instance>,
    wayland_i: Option<khr::wayland_surface::Instance>,
    swap_d: Option<khr::swapchain::Device>,
    /// VK_KHR_incremental_present: presents can say what changed.
    pub incremental: bool,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    pub info: String,
    set_layout: vk::DescriptorSetLayout,
    pipe_layout: vk::PipelineLayout,
    module: vk::ShaderModule,
    samplers: [vk::Sampler; 2],
    /// Descriptor pools, and how many sets of each are in use.
    pools: Vec<(vk::DescriptorPool, u32)>,
    pipes: HashMap<(Blend, vk::Format), vk::Pipeline>,
    slots: Vec<Slot>,
    /// Frames submitted so far; the one being recorded is frame + 1.
    pub frame: u64,
    /// The current frame's command buffer has been begun.
    begun: bool,
    next_uid: u64,
    /// Timestamps (DOTSHELL_GPU_TIME): a query pool, ns per tick.
    ts: Option<(vk::QueryPool, f32)>,
    /// GPU time of the last frames read back (ns), for stats.
    pub gpu_ns: Vec<u64>,
}

fn ok<T>(r: Result<T, vk::Result>, what: &str) -> Result<T, String> {
    r.map_err(|e| format!("{what}: {e:?}"))
}

fn has_ext(list: &[vk::ExtensionProperties], name: &CStr) -> bool {
    list.iter().any(|e| e.extension_name_as_c_str() == Ok(name))
}

impl Vk {
    /// Vulkan 1.3 on a real GPU (integrated first), able to present to
    /// `display` when one is given.
    pub fn new(display: Option<*mut c_void>) -> Result<Vk, String> {
        let entry = unsafe { ash::Entry::load() }.map_err(|e| format!("no libvulkan ({e})"))?;
        let iexts = unsafe { entry.enumerate_instance_extension_properties(None) }.unwrap_or_default();
        let wsi = display.is_some() && has_ext(&iexts, khr::surface::NAME) && has_ext(&iexts, khr::wayland_surface::NAME);
        let mut names = vec![];
        if wsi {
            names.push(khr::surface::NAME.as_ptr());
            names.push(khr::wayland_surface::NAME.as_ptr());
        }
        let app = vk::ApplicationInfo::default().application_name(c"dotshell").api_version(vk::API_VERSION_1_3);
        let instance = ok(unsafe { entry.create_instance(&vk::InstanceCreateInfo::default().application_info(&app).enabled_extension_names(&names), None) }, "instance")?;
        let surface_i = wsi.then(|| khr::surface::Instance::new(&entry, &instance));
        let wayland_i = wsi.then(|| khr::wayland_surface::Instance::new(&entry, &instance));
        Self::device(entry, instance, surface_i, wayland_i, display)
    }

    fn device(
        entry: ash::Entry,
        instance: ash::Instance,
        surface_i: Option<khr::surface::Instance>,
        wayland_i: Option<khr::wayland_surface::Instance>,
        display: Option<*mut c_void>,
    ) -> Result<Vk, String> {
        let fail = |instance: ash::Instance, e: String| {
            unsafe { instance.destroy_instance(None) };
            Err(e)
        };
        let pdevs = match unsafe { instance.enumerate_physical_devices() } {
            Ok(p) => p,
            Err(e) => return fail(instance, format!("devices: {e:?}")),
        };
        // (rank, device, queue family)
        let mut best: Option<(u32, vk::PhysicalDevice, u32)> = None;
        for &pd in &pdevs {
            let props = unsafe { instance.get_physical_device_properties(pd) };
            if props.api_version < vk::API_VERSION_1_3 {
                continue;
            }
            let rank = match props.device_type {
                vk::PhysicalDeviceType::INTEGRATED_GPU => 0,
                vk::PhysicalDeviceType::DISCRETE_GPU => 1,
                vk::PhysicalDeviceType::VIRTUAL_GPU => 2,
                // Fine for a test, but slower than drawing on the CPU.
                vk::PhysicalDeviceType::CPU if cfg!(test) => 3,
                _ => continue,
            };
            let qfs = unsafe { instance.get_physical_device_queue_family_properties(pd) };
            let qf = qfs.iter().enumerate().position(|(i, q)| {
                q.queue_flags.contains(vk::QueueFlags::GRAPHICS)
                    && match (&wayland_i, display) {
                        (Some(w), Some(d)) => unsafe { w.get_physical_device_wayland_presentation_support(pd, i as u32, &mut *(d as *mut vk::wl_display)) },
                        _ => true,
                    }
            });
            if let Some(qf) = qf {
                if best.is_none_or(|b| rank < b.0) {
                    best = Some((rank, pd, qf as u32));
                }
            }
        }
        let Some((_, pdev, qfam)) = best else { return fail(instance, "no Vulkan 1.3 GPU".into()) };
        let dexts = unsafe { instance.enumerate_device_extension_properties(pdev) }.unwrap_or_default();
        let swap = surface_i.is_some() && has_ext(&dexts, khr::swapchain::NAME);
        let incremental = swap && has_ext(&dexts, khr::incremental_present::NAME);
        let mut names = vec![];
        if swap {
            names.push(khr::swapchain::NAME.as_ptr());
        }
        if incremental {
            names.push(khr::incremental_present::NAME.as_ptr());
        }
        let prio = [1.0f32];
        let qci = [vk::DeviceQueueCreateInfo::default().queue_family_index(qfam).queue_priorities(&prio)];
        let mut f13 = vk::PhysicalDeviceVulkan13Features::default().dynamic_rendering(true);
        let dci = vk::DeviceCreateInfo::default().queue_create_infos(&qci).enabled_extension_names(&names).push_next(&mut f13);
        let device = match unsafe { instance.create_device(pdev, &dci, None) } {
            Ok(d) => d,
            Err(e) => return fail(instance, format!("device: {e:?}")),
        };
        let queue = unsafe { device.get_device_queue(qfam, 0) };
        let mut driver = vk::PhysicalDeviceDriverProperties::default();
        let mut p2 = vk::PhysicalDeviceProperties2::default().push_next(&mut driver);
        unsafe { instance.get_physical_device_properties2(pdev, &mut p2) };
        let props = p2.properties;
        let name = props.device_name_as_c_str().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let dinfo = driver.driver_info_as_c_str().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let kind = match props.device_type {
            vk::PhysicalDeviceType::INTEGRATED_GPU => "IntegratedGpu",
            vk::PhysicalDeviceType::DISCRETE_GPU => "DiscreteGpu",
            _ => "VirtualGpu",
        };
        let info = format!("{name} (Vulkan, {kind}, {dinfo})");
        let mem_props = unsafe { instance.get_physical_device_memory_properties(pdev) };
        let swap_d = swap.then(|| khr::swapchain::Device::new(&instance, &device));
        let ts = (std::env::var_os("DOTSHELL_GPU_TIME").is_some() && props.limits.timestamp_compute_and_graphics == vk::TRUE)
            .then(|| {
                let qp = unsafe { device.create_query_pool(&vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(2 * FRAMES as u32), None) }.ok()?;
                Some((qp, props.limits.timestamp_period))
            })
            .flatten();
        let mut v = Vk {
            _entry: entry,
            instance,
            pdev,
            device,
            queue,
            qfam,
            surface_i,
            wayland_i,
            swap_d,
            incremental,
            mem_props,
            info,
            set_layout: vk::DescriptorSetLayout::null(),
            pipe_layout: vk::PipelineLayout::null(),
            module: vk::ShaderModule::null(),
            samplers: [vk::Sampler::null(); 2],
            pools: vec![],
            pipes: HashMap::new(),
            slots: vec![],
            frame: 0,
            begun: false,
            next_uid: 16,
            ts,
            gpu_ns: vec![],
        };
        // From here on Drop tears down whatever was made.
        v.objects()?;
        Ok(v)
    }

    /// The layouts, shader, samplers and per-frame command buffers.
    fn objects(&mut self) -> Result<(), String> {
        let d = &self.device;
        let bindings = [
            vk::DescriptorSetLayoutBinding::default().binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).descriptor_count(1).stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT),
            vk::DescriptorSetLayoutBinding::default().binding(1).descriptor_type(vk::DescriptorType::SAMPLER).descriptor_count(1).stage_flags(vk::ShaderStageFlags::FRAGMENT),
        ];
        self.set_layout = ok(unsafe { d.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None) }, "set layout")?;
        let ranges = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT).offset(0).size(16)];
        let sets = [self.set_layout];
        self.pipe_layout = ok(unsafe { d.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&sets).push_constant_ranges(&ranges), None) }, "pipeline layout")?;
        let words: Vec<u32> = SPIRV.chunks_exact(4).map(|c| u32::from_le_bytes(c.try_into().unwrap())).collect();
        self.module = ok(unsafe { d.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(&words), None) }, "shader")?;
        for (i, f) in [vk::Filter::NEAREST, vk::Filter::LINEAR].into_iter().enumerate() {
            let ci = vk::SamplerCreateInfo::default()
                .mag_filter(f)
                .min_filter(f)
                .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                .max_lod(32.0);
            self.samplers[i] = ok(unsafe { d.create_sampler(&ci, None) }, "sampler")?;
        }
        for _ in 0..FRAMES {
            let pool = ok(unsafe { d.create_command_pool(&vk::CommandPoolCreateInfo::default().queue_family_index(self.qfam).flags(vk::CommandPoolCreateFlags::TRANSIENT), None) }, "command pool")?;
            let cmd = ok(unsafe { d.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).level(vk::CommandBufferLevel::PRIMARY).command_buffer_count(1)) }, "command buffer")?[0];
            let fence = ok(unsafe { d.create_fence(&vk::FenceCreateInfo::default(), None) }, "fence")?;
            self.slots.push(Slot { pool, cmd, fence, frame: 0, inst: None, staging: None, staged: 0 });
        }
        Ok(())
    }

    fn memory(&self, req: vk::MemoryRequirements, want: vk::MemoryPropertyFlags) -> Result<vk::DeviceMemory, String> {
        let t = (0..self.mem_props.memory_type_count)
            .find(|&i| req.memory_type_bits & (1 << i) != 0 && self.mem_props.memory_types[i as usize].property_flags.contains(want))
            .ok_or_else(|| format!("no memory type {want:?}"))?;
        ok(unsafe { self.device.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(t), None) }, "memory")
    }

    /// A host-visible, coherent buffer, mapped.
    pub fn buffer(&self, size: u64, usage: vk::BufferUsageFlags) -> Result<Buf, String> {
        let d = &self.device;
        let buf = ok(unsafe { d.create_buffer(&vk::BufferCreateInfo::default().size(size).usage(usage), None) }, "buffer")?;
        let req = unsafe { d.get_buffer_memory_requirements(buf) };
        let mem = match self.memory(req, vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT) {
            Ok(m) => m,
            Err(e) => {
                unsafe { d.destroy_buffer(buf, None) };
                return Err(e);
            }
        };
        let res = unsafe { d.bind_buffer_memory(buf, mem, 0) }.and_then(|_| unsafe { d.map_memory(mem, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()) });
        match res {
            Ok(p) => Ok(Buf { buf, mem, ptr: p as *mut u8, size }),
            Err(e) => {
                unsafe {
                    d.destroy_buffer(buf, None);
                    d.free_memory(mem, None);
                }
                Err(format!("map: {e:?}"))
            }
        }
    }

    /// Another descriptor pool: its place in `pools`.
    fn pool(&mut self) -> Result<usize, String> {
        let sizes = [
            vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLED_IMAGE, descriptor_count: POOL_SETS },
            vk::DescriptorPoolSize { ty: vk::DescriptorType::SAMPLER, descriptor_count: POOL_SETS },
        ];
        let ci = vk::DescriptorPoolCreateInfo::default().flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET).max_sets(POOL_SETS).pool_sizes(&sizes);
        self.pools.push((ok(unsafe { self.device.create_descriptor_pool(&ci, None) }, "descriptor pool")?, 0));
        Ok(self.pools.len() - 1)
    }

    fn sets(&mut self, view: vk::ImageView) -> Result<([vk::DescriptorSet; 2], vk::DescriptorPool), String> {
        let layouts = [self.set_layout, self.set_layout];
        // The first with room, so that the later ones empty and can go.
        // (Freed sets can leave a pool in pieces: then it says no.)
        let room = (0..self.pools.len()).filter(|&i| self.pools[i].1 + 2 <= POOL_SETS);
        let found = room.map(|i| (i, take_sets(&self.device, self.pools[i].0, &layouts))).find(|x| x.1.is_ok());
        let (at, sets) = match found {
            Some((at, sets)) => (at, sets?),
            None => {
                let at = self.pool()?;
                (at, take_sets(&self.device, self.pools[at].0, &layouts)?)
            }
        };
        self.pools[at].1 += 2;
        let pool = self.pools[at].0;
        for (k, &set) in sets.iter().enumerate() {
            let ii = [vk::DescriptorImageInfo::default().image_view(view).image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
            let si = [vk::DescriptorImageInfo::default().sampler(self.samplers[k])];
            let w = [
                vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::SAMPLED_IMAGE).image_info(&ii),
                vk::WriteDescriptorSet::default().dst_set(set).dst_binding(1).descriptor_type(vk::DescriptorType::SAMPLER).image_info(&si),
            ];
            unsafe { self.device.update_descriptor_sets(&w, &[]) };
        }
        Ok(([sets[0], sets[1]], pool))
    }

    /// A w x h image to sample (and, if `target`, to draw into).
    pub fn texture(&mut self, w: u32, h: u32, format: vk::Format, target: bool) -> Result<Rc<Tex>, String> {
        let (w, h) = (w.max(1), h.max(1));
        let mut usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST;
        if target {
            usage |= vk::ImageUsageFlags::COLOR_ATTACHMENT | vk::ImageUsageFlags::TRANSFER_SRC;
        }
        let d = &self.device;
        let ci = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(format)
            .extent(vk::Extent3D { width: w, height: h, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(usage)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = ok(unsafe { d.create_image(&ci, None) }, "image")?;
        let req = unsafe { d.get_image_memory_requirements(image) };
        let mem = match self.memory(req, vk::MemoryPropertyFlags::DEVICE_LOCAL).and_then(|m| ok(unsafe { d.bind_image_memory(image, m, 0) }, "bind").map(|_| m)) {
            Ok(m) => m,
            Err(e) => {
                unsafe { d.destroy_image(image, None) };
                return Err(e);
            }
        };
        let vci = vk::ImageViewCreateInfo::default().image(image).view_type(vk::ImageViewType::TYPE_2D).format(format).subresource_range(COLOR);
        let view = match unsafe { d.create_image_view(&vci, None) } {
            Ok(v) => v,
            Err(e) => {
                unsafe {
                    d.destroy_image(image, None);
                    d.free_memory(mem, None);
                }
                return Err(format!("view: {e:?}"));
            }
        };
        let (sets, pool) = match self.sets(view) {
            Ok(s) => s,
            Err(e) => {
                unsafe {
                    self.device.destroy_image_view(view, None);
                    self.device.destroy_image(image, None);
                    self.device.free_memory(mem, None);
                }
                return Err(e);
            }
        };
        self.next_uid += 1;
        Ok(Rc::new(Tex { uid: self.next_uid, image, view, mem, w, h, format, sets, pool, layout: Cell::new(vk::ImageLayout::UNDEFINED) }))
    }

    pub fn pipeline(&mut self, blend: Blend, format: vk::Format) -> Result<vk::Pipeline, String> {
        if let Some(p) = self.pipes.get(&(blend, format)) {
            return Ok(*p);
        }
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(self.module).name(c"vs"),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(self.module).name(c"fs"),
        ];
        let binds = [vk::VertexInputBindingDescription { binding: 0, stride: INST_SIZE, input_rate: vk::VertexInputRate::INSTANCE }];
        let f4 = vk::Format::R32G32B32A32_SFLOAT;
        let attrs = [
            vk::VertexInputAttributeDescription { location: 0, binding: 0, format: f4, offset: 0 },
            vk::VertexInputAttributeDescription { location: 1, binding: 0, format: f4, offset: 16 },
            vk::VertexInputAttributeDescription { location: 2, binding: 0, format: f4, offset: 32 },
            vk::VertexInputAttributeDescription { location: 3, binding: 0, format: f4, offset: 48 },
            vk::VertexInputAttributeDescription { location: 4, binding: 0, format: vk::Format::R32_UINT, offset: 64 },
        ];
        let vi = vk::PipelineVertexInputStateCreateInfo::default().vertex_binding_descriptions(&binds).vertex_attribute_descriptions(&attrs);
        let ia = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
        let vp = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let rs = vk::PipelineRasterizationStateCreateInfo::default().polygon_mode(vk::PolygonMode::FILL).cull_mode(vk::CullModeFlags::NONE).line_width(1.0);
        let ms = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let (on, src, dst) = match blend {
            // Premultiplied over, and plain addition, for colour and alpha alike.
            Blend::Over => (true, vk::BlendFactor::ONE, vk::BlendFactor::ONE_MINUS_SRC_ALPHA),
            Blend::Add => (true, vk::BlendFactor::ONE, vk::BlendFactor::ONE),
            Blend::Replace => (false, vk::BlendFactor::ONE, vk::BlendFactor::ZERO),
        };
        let att = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(on)
            .src_color_blend_factor(src)
            .dst_color_blend_factor(dst)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(src)
            .dst_alpha_blend_factor(dst)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let cb = vk::PipelineColorBlendStateCreateInfo::default().attachments(&att);
        let dyns = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let ds = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyns);
        let formats = [format];
        let mut rendering = vk::PipelineRenderingCreateInfo::default().color_attachment_formats(&formats);
        let ci = vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vi)
            .input_assembly_state(&ia)
            .viewport_state(&vp)
            .rasterization_state(&rs)
            .multisample_state(&ms)
            .color_blend_state(&cb)
            .dynamic_state(&ds)
            .layout(self.pipe_layout)
            .push_next(&mut rendering);
        let p = unsafe { self.device.create_graphics_pipelines(vk::PipelineCache::null(), &[ci], None) }.map_err(|(_, e)| format!("pipeline: {e:?}"))?[0];
        self.pipes.insert((blend, format), p);
        Ok(p)
    }

    // ---- the frame -----------------------------------------------------------------

    fn slot(&self) -> usize {
        (self.frame as usize + 1) % FRAMES
    }

    pub fn cmd(&self) -> vk::CommandBuffer {
        self.slots[self.slot()].cmd
    }

    /// Starts recording the next frame (once): its slot's last frame is waited
    /// for, what died before that is destroyed, and its command buffer begun.
    pub fn begin(&mut self) -> Result<(), String> {
        if self.begun {
            return Ok(());
        }
        let s = self.slot();
        if self.slots[s].frame > 0 {
            let d = &self.device;
            ok(unsafe { d.wait_for_fences(&[self.slots[s].fence], true, u64::MAX) }, "fence")?;
            ok(unsafe { d.reset_fences(&[self.slots[s].fence]) }, "fence reset")?;
            if let Some((qp, period)) = self.ts {
                let mut t = [0u64; 2];
                if unsafe { d.get_query_pool_results(qp, 2 * s as u32, &mut t, vk::QueryResultFlags::TYPE_64) }.is_ok() && t[1] >= t[0] {
                    self.gpu_ns.push(((t[1] - t[0]) as f64 * period as f64) as u64);
                }
            }
        }
        // Frames finish in order: everything up to this slot's last one is done.
        let done = self.slots[s].frame;
        self.bury_done(done);
        NOW.store(self.frame + 1, Ordering::Relaxed);
        let d = &self.device;
        let slot = &mut self.slots[s];
        slot.staged = 0;
        ok(unsafe { d.reset_command_pool(slot.pool, vk::CommandPoolResetFlags::empty()) }, "pool reset")?;
        ok(unsafe { d.begin_command_buffer(slot.cmd, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT)) }, "begin")?;
        if let Some((qp, _)) = self.ts {
            unsafe {
                d.cmd_reset_query_pool(slot.cmd, qp, 2 * s as u32, 2);
                d.cmd_write_timestamp(slot.cmd, vk::PipelineStageFlags::TOP_OF_PIPE, qp, 2 * s as u32);
            }
        }
        self.begun = true;
        Ok(())
    }

    /// Destroys what was let go of up to frame `done` (which has finished).
    fn bury_done(&mut self, done: u64) {
        let d = &self.device;
        let mut g = GRAVE.lock().unwrap_or_else(|e| e.into_inner());
        let mut i = 0;
        while i < g.len() {
            if g[i].0 <= done {
                let (_, x) = g.swap_remove(i);
                if let Dead::Image(.., pool) = &x {
                    if let Some(p) = self.pools.iter_mut().find(|p| p.0 == *pool) {
                        p.1 -= 2;
                    }
                }
                unsafe { destroy(d, x) };
            } else {
                i += 1;
            }
        }
    }

    /// Room for `n` bytes in this frame's staging buffer: (buffer, offset).
    fn stage(&mut self, data: &[u8]) -> Result<(vk::Buffer, u64), String> {
        let s = self.slot();
        let n = data.len() as u64;
        let at = self.slots[s].staged.div_ceil(16) * 16;
        let fits = self.slots[s].staging.as_ref().is_some_and(|b| at + n <= b.size);
        let at = if fits {
            at
        } else {
            // A bigger one (the old one is buried with this frame: copies may read it).
            let size = (n.max(self.slots[s].staging.as_ref().map_or(0, |b| b.size) * 2)).max(256 * 1024).next_power_of_two();
            self.slots[s].staging = Some(self.buffer(size, vk::BufferUsageFlags::TRANSFER_SRC)?);
            0
        };
        let b = self.slots[s].staging.as_ref().unwrap();
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), b.ptr.add(at as usize), data.len()) };
        let buf = b.buf;
        self.slots[s].staged = at + n;
        Ok((buf, at))
    }

    /// Moves `tex` to `to`, waiting for what used it as it was.
    pub fn transition(&self, tex: &Tex, to: vk::ImageLayout) {
        let from = tex.layout.get();
        if from == to {
            return;
        }
        barrier(&self.device, self.cmd(), tex.image, from, to);
        tex.layout.set(to);
    }

    /// `data` (rows of w * bpp bytes) into `tex` at (x, y).
    pub fn upload(&mut self, tex: &Tex, x: u32, y: u32, w: u32, h: u32, data: &[u8]) -> Result<(), String> {
        self.begin()?;
        let (buf, at) = self.stage(data)?;
        self.transition(tex, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        let region = vk::BufferImageCopy::default()
            .buffer_offset(at)
            .image_subresource(vk::ImageSubresourceLayers { aspect_mask: vk::ImageAspectFlags::COLOR, mip_level: 0, base_array_layer: 0, layer_count: 1 })
            .image_offset(vk::Offset3D { x: x as i32, y: y as i32, z: 0 })
            .image_extent(vk::Extent3D { width: w, height: h, depth: 1 });
        unsafe { self.device.cmd_copy_buffer_to_image(self.cmd(), buf, tex.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &[region]) };
        self.transition(tex, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        Ok(())
    }

    /// Every pixel of `tex` transparent, ready to sample.
    pub fn clear(&mut self, tex: &Tex) -> Result<(), String> {
        self.begin()?;
        self.transition(tex, vk::ImageLayout::TRANSFER_DST_OPTIMAL);
        let c = vk::ClearColorValue { float32: [0.0; 4] };
        unsafe { self.device.cmd_clear_color_image(self.cmd(), tex.image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &c, &[COLOR]) };
        self.transition(tex, vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL);
        Ok(())
    }

    /// The frame's instances, in its slot's mapped buffer.
    pub fn instances(&mut self, bytes: &[u8]) -> Result<Option<vk::Buffer>, String> {
        if bytes.is_empty() {
            return Ok(None);
        }
        let s = self.slot();
        let n = bytes.len() as u64;
        if self.slots[s].inst.as_ref().is_none_or(|b| b.size < n) {
            let size = n.next_power_of_two().max(64 * 1024);
            self.slots[s].inst = Some(self.buffer(size, vk::BufferUsageFlags::VERTEX_BUFFER)?);
        }
        let b = self.slots[s].inst.as_ref().unwrap();
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), b.ptr, bytes.len()) };
        Ok(Some(b.buf))
    }

    /// Opens a pass drawing into `t` (whose layout is `from`), cleared to
    /// `clear` (premultiplied) or kept.
    pub fn begin_pass(&self, t: Target, from: vk::ImageLayout, clear: Option<[f32; 4]>, instances: Option<vk::Buffer>) {
        let (d, cmd) = (&self.device, self.cmd());
        if from != vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL {
            let old = if clear.is_some() { vk::ImageLayout::UNDEFINED } else { from };
            transition(d, cmd, t.image, from, old, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL);
        }
        let att = [vk::RenderingAttachmentInfo::default()
            .image_view(t.view)
            .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
            .load_op(if clear.is_some() { vk::AttachmentLoadOp::CLEAR } else { vk::AttachmentLoadOp::LOAD })
            .store_op(vk::AttachmentStoreOp::STORE)
            .clear_value(vk::ClearValue { color: vk::ClearColorValue { float32: clear.unwrap_or([0.0; 4]) } })];
        let area = vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent: vk::Extent2D { width: t.w, height: t.h } };
        let ri = vk::RenderingInfo::default().render_area(area).layer_count(1).color_attachments(&att);
        let size = [t.w as f32, t.h as f32, 0.0, 0.0];
        let pc: Vec<u8> = size.iter().flat_map(|f| f.to_le_bytes()).collect();
        unsafe {
            d.cmd_begin_rendering(cmd, &ri);
            d.cmd_set_viewport(cmd, 0, &[vk::Viewport { x: 0.0, y: 0.0, width: t.w as f32, height: t.h as f32, min_depth: 0.0, max_depth: 1.0 }]);
            d.cmd_push_constants(cmd, self.pipe_layout, vk::ShaderStageFlags::VERTEX | vk::ShaderStageFlags::FRAGMENT, 0, &pc);
            if let Some(b) = instances {
                d.cmd_bind_vertex_buffers(cmd, 0, &[b], &[0]);
            }
        }
    }

    pub fn bind(&self, pipe: vk::Pipeline) {
        unsafe { self.device.cmd_bind_pipeline(self.cmd(), vk::PipelineBindPoint::GRAPHICS, pipe) };
    }

    /// Draws instances `start..end` sampling `set`, clipped to `clip` (x0, y0, x1, y1).
    pub fn draw(&self, set: vk::DescriptorSet, clip: [i32; 4], start: u32, end: u32) {
        let (d, cmd) = (&self.device, self.cmd());
        let sc = vk::Rect2D { offset: vk::Offset2D { x: clip[0], y: clip[1] }, extent: vk::Extent2D { width: (clip[2] - clip[0]) as u32, height: (clip[3] - clip[1]) as u32 } };
        unsafe {
            d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipe_layout, 0, &[set], &[]);
            d.cmd_set_scissor(cmd, 0, &[sc]);
            d.cmd_draw(cmd, 4, end - start, 0, start);
        }
    }

    /// Closes the pass; the target goes to `to` (sampled next, or presented).
    pub fn end_pass(&self, image: vk::Image, to: vk::ImageLayout) {
        unsafe { self.device.cmd_end_rendering(self.cmd()) };
        barrier(&self.device, self.cmd(), image, vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL, to);
    }

    /// `tex` copied into `buf` (rows of w * 4 bytes), for reading back.
    pub fn copy_out(&self, tex: &Tex, buf: vk::Buffer) {
        self.transition(tex, vk::ImageLayout::TRANSFER_SRC_OPTIMAL);
        let region = vk::BufferImageCopy::default()
            .image_subresource(vk::ImageSubresourceLayers { aspect_mask: vk::ImageAspectFlags::COLOR, mip_level: 0, base_array_layer: 0, layer_count: 1 })
            .image_extent(vk::Extent3D { width: tex.w, height: tex.h, depth: 1 });
        unsafe {
            self.device.cmd_copy_image_to_buffer(self.cmd(), tex.image, vk::ImageLayout::TRANSFER_SRC_OPTIMAL, buf, &[region]);
            let b = [vk::BufferMemoryBarrier::default()
                .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::HOST_READ)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(buf)
                .size(vk::WHOLE_SIZE)];
            self.device.cmd_pipeline_barrier(self.cmd(), vk::PipelineStageFlags::TRANSFER, vk::PipelineStageFlags::HOST, vk::DependencyFlags::empty(), &[], &b, &[]);
        }
    }

    /// Ends and submits the frame, waiting on `wait` (an acquired image) and
    /// signalling `signal` (its present) if given.
    pub fn submit(&mut self, wait: Option<vk::Semaphore>, signal: Option<vk::Semaphore>) -> Result<(), String> {
        self.begin()?;
        let s = self.slot();
        let (d, cmd) = (&self.device, self.slots[s].cmd);
        if let Some((qp, _)) = self.ts {
            unsafe { d.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, qp, 2 * s as u32 + 1) };
        }
        self.begun = false;
        ok(unsafe { d.end_command_buffer(cmd) }, "end")?;
        let waits: Vec<vk::Semaphore> = wait.into_iter().collect();
        let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let signals: Vec<vk::Semaphore> = signal.into_iter().collect();
        let cmds = [cmd];
        let si = vk::SubmitInfo::default().wait_semaphores(&waits).wait_dst_stage_mask(&stages[..waits.len()]).command_buffers(&cmds).signal_semaphores(&signals);
        let r = unsafe { d.queue_submit(self.queue, &[si], self.slots[s].fence) };
        self.frame += 1;
        self.slots[s].frame = self.frame;
        ok(r, "submit")
    }

    /// Waits for the last frame submitted.
    pub fn wait(&self) {
        let s = (self.frame as usize) % FRAMES;
        if self.slots[s].frame == self.frame && self.frame > 0 {
            let _ = unsafe { self.device.wait_for_fences(&[self.slots[s].fence], true, u64::MAX) };
        }
    }

    /// Everything finished; every buried object destroyed.
    pub fn idle(&mut self) {
        if self.begun {
            // A frame was started and never sent: send it empty.
            let _ = self.submit(None, None);
        }
        unsafe {
            let _ = self.device.device_wait_idle();
        }
        self.bury_done(u64::MAX);
    }

    /// Drops what is kept only for speed (staging and instance buffers, empty
    /// descriptor pools).
    pub fn trim(&mut self) {
        self.idle();
        for s in &mut self.slots {
            s.inst = None;
            s.staging = None;
        }
        self.bury_done(u64::MAX);
        let d = &self.device;
        self.pools.retain(|&(p, used)| {
            if used == 0 {
                unsafe { d.destroy_descriptor_pool(p, None) };
            }
            used > 0
        });
    }

    pub fn gpu_time(&mut self) -> Vec<u64> {
        std::mem::take(&mut self.gpu_ns)
    }

    // ---- swapchains -----------------------------------------------------------------

    /// A Vulkan surface on a wl_surface, if it can be shown the way the
    /// shell needs: an 8-bit format, premultiplied alpha, and presents that
    /// never block (mailbox or immediate).
    ///
    /// # Safety
    /// `display` and `surface` must outlive the returned Swap.
    pub unsafe fn swap(&self, display: *mut c_void, surface: *mut c_void) -> Result<Swap, String> {
        let (Some(si), Some(wi), Some(_)) = (&self.surface_i, &self.wayland_i, &self.swap_d) else {
            return Err("no Vulkan WSI for Wayland".into());
        };
        let ci = vk::WaylandSurfaceCreateInfoKHR::default().display(display as *mut _).surface(surface as *mut _);
        let surf = ok(unsafe { wi.create_wayland_surface(&ci, None) }, "surface")?;
        let res = (|| {
            if !ok(unsafe { si.get_physical_device_surface_support(self.pdev, self.qfam, surf) }, "support")? {
                return Err("the queue can't present here".to_string());
            }
            let formats = ok(unsafe { si.get_physical_device_surface_formats(self.pdev, surf) }, "formats")?;
            let format = [vk::Format::B8G8R8A8_UNORM, vk::Format::R8G8B8A8_UNORM]
                .into_iter()
                .find(|f| formats.iter().any(|sf| sf.format == *f && sf.color_space == vk::ColorSpaceKHR::SRGB_NONLINEAR))
                .ok_or_else(|| format!("no plain 8-bit format in {:?}", formats.iter().map(|f| f.format).collect::<Vec<_>>()))?;
            let caps = ok(unsafe { si.get_physical_device_surface_capabilities(self.pdev, surf) }, "capabilities")?;
            if !caps.supported_composite_alpha.contains(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED) {
                return Err(format!("no premultiplied alpha (only {:?})", caps.supported_composite_alpha));
            }
            // Never block in present: frames are paced by our own frame
            // callbacks, and FIFO waits for one forever on a surface the
            // compositor isn't repainting (an output that is off), which would
            // freeze the whole shell.
            let modes = ok(unsafe { si.get_physical_device_surface_present_modes(self.pdev, surf) }, "present modes")?;
            let mode = [vk::PresentModeKHR::MAILBOX, vk::PresentModeKHR::IMMEDIATE]
                .into_iter()
                .find(|m| modes.contains(m))
                .ok_or_else(|| format!("presenting would block (only {modes:?})"))?;
            Ok((format, mode))
        })();
        match res {
            Ok((format, mode)) => Ok(Swap { surface: surf, chain: vk::SwapchainKHR::null(), images: vec![], views: vec![], done: vec![], acquire: [vk::Semaphore::null(); 3], format, mode, w: 0, h: 0, stale: true }),
            Err(e) => {
                unsafe { si.destroy_surface(surf, None) };
                Err(e)
            }
        }
    }

    /// (Re)makes the swapchain at w x h.
    pub fn configure(&mut self, s: &mut Swap, w: u32, h: u32) -> Result<(), String> {
        if self.surface_i.is_none() || self.swap_d.is_none() {
            return Err("no WSI".into());
        }
        self.idle();
        let (Some(si), Some(sd)) = (&self.surface_i, &self.swap_d) else { return Err("no WSI".into()) };
        let d = &self.device;
        let caps = ok(unsafe { si.get_physical_device_surface_capabilities(self.pdev, s.surface) }, "capabilities")?;
        let mut count = caps.min_image_count.max(2);
        if caps.max_image_count > 0 {
            count = count.min(caps.max_image_count);
        }
        let ci = vk::SwapchainCreateInfoKHR::default()
            .surface(s.surface)
            .min_image_count(count)
            .image_format(s.format)
            .image_color_space(vk::ColorSpaceKHR::SRGB_NONLINEAR)
            .image_extent(vk::Extent2D { width: w, height: h })
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(vk::SurfaceTransformFlagsKHR::IDENTITY)
            .composite_alpha(vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED)
            .present_mode(s.mode)
            .clipped(true)
            .old_swapchain(s.chain);
        let chain = ok(unsafe { sd.create_swapchain(&ci, None) }, "swapchain");
        unsafe {
            s.release(d, sd);
            if s.chain != vk::SwapchainKHR::null() {
                sd.destroy_swapchain(s.chain, None);
                s.chain = vk::SwapchainKHR::null();
            }
        }
        let chain = chain?;
        s.chain = chain;
        s.images = ok(unsafe { sd.get_swapchain_images(chain) }, "images")?;
        for &img in &s.images {
            let vci = vk::ImageViewCreateInfo::default().image(img).view_type(vk::ImageViewType::TYPE_2D).format(s.format).subresource_range(COLOR);
            s.views.push(ok(unsafe { d.create_image_view(&vci, None) }, "view")?);
            s.done.push(ok(unsafe { d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }, "semaphore")?);
        }
        for a in &mut s.acquire {
            *a = ok(unsafe { d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None) }, "semaphore")?;
        }
        (s.w, s.h, s.stale) = (w, h, true);
        Ok(())
    }

    /// The next image to draw into: (index, the semaphore its acquire signals).
    /// Err(None): out of date (configure again).
    pub fn acquire(&mut self, s: &Swap) -> Result<(u32, vk::Semaphore), Option<String>> {
        let sd = self.swap_d.as_ref().ok_or(Some("no WSI".to_string()))?;
        // This frame's semaphore was last waited on three frames ago, which
        // begin() has seen finish.
        let sem = s.acquire[((self.frame + 1) % 3) as usize];
        match unsafe { sd.acquire_next_image(s.chain, 500_000_000, sem, vk::Fence::null()) } {
            Ok((i, _)) => Ok((i, sem)),
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Err(None),
            Err(e) => Err(Some(format!("acquire: {e:?}"))),
        }
    }

    /// Presents image `i`, saying which `rects` changed (all, if None).
    /// Ok(false): suboptimal or out of date (configure before the next).
    pub fn present(&self, s: &Swap, i: u32, rects: Option<&[vk::RectLayerKHR]>) -> Result<bool, String> {
        let sd = self.swap_d.as_ref().ok_or("no WSI")?;
        let waits = [s.done[i as usize]];
        let chains = [s.chain];
        let idx = [i];
        let region = [vk::PresentRegionKHR::default().rectangles(rects.unwrap_or(&[]))];
        let mut regions = vk::PresentRegionsKHR::default().regions(&region);
        let mut pi = vk::PresentInfoKHR::default().wait_semaphores(&waits).swapchains(&chains).image_indices(&idx);
        if self.incremental && rects.is_some_and(|r| !r.is_empty()) {
            pi = pi.push_next(&mut regions);
        }
        match unsafe { sd.queue_present(self.queue, &pi) } {
            Ok(false) => Ok(true),
            Ok(true) | Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => Ok(false),
            Err(e) => Err(format!("present: {e:?}")),
        }
    }

    pub fn drop_swap(&mut self, mut s: Swap) {
        self.idle();
        if let (Some(si), Some(sd)) = (&self.surface_i, &self.swap_d) {
            unsafe {
                s.release(&self.device, sd);
                if s.chain != vk::SwapchainKHR::null() {
                    sd.destroy_swapchain(s.chain, None);
                }
                si.destroy_surface(s.surface, None);
            }
        }
        s.chain = vk::SwapchainKHR::null();
        s.surface = vk::SurfaceKHR::null();
    }
}

impl Drop for Vk {
    fn drop(&mut self) {
        self.idle();
        let d = &self.device;
        unsafe {
            for s in self.slots.drain(..) {
                drop(s.inst);
                drop(s.staging);
                d.destroy_fence(s.fence, None);
                d.destroy_command_pool(s.pool, None);
            }
        }
        self.bury_done(u64::MAX);
        let d = &self.device;
        unsafe {
            for (_, p) in self.pipes.drain() {
                d.destroy_pipeline(p, None);
            }
            for (p, _) in self.pools.drain(..) {
                d.destroy_descriptor_pool(p, None);
            }
            for s in self.samplers {
                d.destroy_sampler(s, None);
            }
            if let Some((qp, _)) = self.ts {
                d.destroy_query_pool(qp, None);
            }
            d.destroy_shader_module(self.module, None);
            d.destroy_pipeline_layout(self.pipe_layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_device(None);
            self.instance.destroy_instance(None);
        }
    }
}

/// A swapchain on one wl_surface.
pub struct Swap {
    surface: vk::SurfaceKHR,
    chain: vk::SwapchainKHR,
    images: Vec<vk::Image>,
    views: Vec<vk::ImageView>,
    /// Per image: signalled when its frame is drawn, waited on by its present.
    done: Vec<vk::Semaphore>,
    acquire: [vk::Semaphore; 3],
    pub format: vk::Format,
    pub mode: vk::PresentModeKHR,
    pub w: u32,
    pub h: u32,
    /// Just (re)made: the next present says everything changed.
    pub stale: bool,
}

impl Swap {
    pub fn target(&self, i: u32) -> Target {
        Target { image: self.images[i as usize], view: self.views[i as usize], format: self.format, w: self.w, h: self.h }
    }

    pub fn done(&self, i: u32) -> vk::Semaphore {
        self.done[i as usize]
    }

    pub fn configured(&self) -> bool {
        self.chain != vk::SwapchainKHR::null()
    }

    /// The images' views and semaphores (the caller made sure nothing uses them).
    unsafe fn release(&mut self, d: &ash::Device, _sd: &khr::swapchain::Device) {
        unsafe {
            for v in self.views.drain(..) {
                d.destroy_image_view(v, None);
            }
            for s in self.done.drain(..) {
                d.destroy_semaphore(s, None);
            }
            for a in &mut self.acquire {
                if *a != vk::Semaphore::null() {
                    d.destroy_semaphore(*a, None);
                    *a = vk::Semaphore::null();
                }
            }
        }
        self.images.clear();
    }
}

const COLOR: vk::ImageSubresourceRange = vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 };

/// What a layout is waited on / made available by.
fn usage(l: vk::ImageLayout) -> (vk::PipelineStageFlags, vk::AccessFlags) {
    match l {
        // A swapchain image just acquired: its semaphore is waited on at
        // colour output, so the transition must wait there too.
        vk::ImageLayout::UNDEFINED | vk::ImageLayout::PRESENT_SRC_KHR => (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::empty()),
        vk::ImageLayout::TRANSFER_DST_OPTIMAL => (vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_WRITE),
        vk::ImageLayout::TRANSFER_SRC_OPTIMAL => (vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_READ),
        vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL => (vk::PipelineStageFlags::VERTEX_SHADER | vk::PipelineStageFlags::FRAGMENT_SHADER, vk::AccessFlags::SHADER_READ),
        vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL => (vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT, vk::AccessFlags::COLOR_ATTACHMENT_READ | vk::AccessFlags::COLOR_ATTACHMENT_WRITE),
        _ => (vk::PipelineStageFlags::ALL_COMMANDS, vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE),
    }
}

fn barrier(d: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image, from: vk::ImageLayout, to: vk::ImageLayout) {
    transition(d, cmd, image, from, from, to)
}

/// `image` from `old` (UNDEFINED: its contents dropped) to `to`, after what
/// used it as `was` (reads of it must finish before it is overwritten).
fn transition(d: &ash::Device, cmd: vk::CommandBuffer, image: vk::Image, was: vk::ImageLayout, old: vk::ImageLayout, to: vk::ImageLayout) {
    let (ss, sa) = usage(was);
    let (ds, da) = usage(to);
    // Something leaving a colour attachment for the screen still needs its
    // writes done before the present's semaphore.
    let ds = if to == vk::ImageLayout::PRESENT_SRC_KHR { vk::PipelineStageFlags::BOTTOM_OF_PIPE } else { ds };
    let b = [vk::ImageMemoryBarrier::default()
        .src_access_mask(sa)
        .dst_access_mask(da)
        .old_layout(old)
        .new_layout(to)
        .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
        .image(image)
        .subresource_range(COLOR)];
    unsafe { d.cmd_pipeline_barrier(cmd, ss, ds, vk::DependencyFlags::empty(), &[], &[], &b) };
}

fn take_sets(d: &ash::Device, pool: vk::DescriptorPool, layouts: &[vk::DescriptorSetLayout]) -> Result<Vec<vk::DescriptorSet>, String> {
    ok(unsafe { d.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(pool).set_layouts(layouts)) }, "descriptor sets")
}

unsafe fn destroy(d: &ash::Device, x: Dead) {
    unsafe {
        match x {
            Dead::Image(image, view, mem, sets, pool) => {
                let _ = d.free_descriptor_sets(pool, &sets);
                d.destroy_image_view(view, None);
                d.destroy_image(image, None);
                d.free_memory(mem, None);
            }
            Dead::Buffer(buf, mem) => {
                d.destroy_buffer(buf, None);
                d.free_memory(mem, None);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Images that come and go use the same descriptor pools again. (Needs a
    /// Vulkan device, a software one will do; without one there is nothing to
    /// test.)
    #[test]
    fn pools_are_used_again() {
        let Ok(mut vk) = Vk::new(None) else { return eprintln!("no Vulkan here: not tested") };
        let f = vk::Format::R8G8B8A8_UNORM;
        let kept = vk.texture(4, 4, f, false).unwrap();
        for _ in 0..50 {
            let some: Vec<_> = (0..40).map(|_| vk.texture(4, 4, f, false).unwrap()).collect();
            drop(some);
            vk.idle();
        }
        assert_eq!(vk.pools.len(), 1);
        assert_eq!(vk.pools[0].1, 2);
        // More than one pool holds, then nothing: the spare ones go.
        let many: Vec<_> = (0..300).map(|_| vk.texture(4, 4, f, false).unwrap()).collect();
        assert_eq!(vk.pools.len(), 3);
        drop(many);
        vk.trim();
        assert_eq!(vk.pools.len(), 1);
        drop(kept);
        vk.trim();
        assert!(vk.pools.is_empty());
    }
}
