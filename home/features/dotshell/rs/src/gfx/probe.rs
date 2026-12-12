// `dotshell --gpu-probe`: can the GPU renderer show frames on this display?
// Brings up the renderer as the shell would, makes a plain wl_surface (no
// role, so nothing appears on screen), gives it a swapchain and presents a
// few frames through it, then says what it found. Touches nothing else: no
// bus names, no layer surfaces, no command socket.
use super::{gpu, list};
use crate::ui::draw::Rgba;
use std::time::Instant;
use wayland_client::{
    globals::{registry_queue_init, GlobalListContents},
    protocol::{wl_compositor, wl_registry, wl_surface},
    Connection, Dispatch, Proxy, QueueHandle,
};

struct State;

impl Dispatch<wl_registry::WlRegistry, GlobalListContents> for State {
    fn event(_: &mut Self, _: &wl_registry::WlRegistry, _: wl_registry::Event, _: &GlobalListContents, _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_compositor::WlCompositor, ()> for State {
    fn event(_: &mut Self, _: &wl_compositor::WlCompositor, _: wl_compositor::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}
impl Dispatch<wl_surface::WlSurface, ()> for State {
    fn event(_: &mut Self, _: &wl_surface::WlSurface, _: wl_surface::Event, _: &(), _: &Connection, _: &QueueHandle<Self>) {}
}

pub fn run() -> i32 {
    // The GPU goes before the connection it was made on (its WSI holds the
    // wl_display), as start_gpu does on failure.
    let fail = |what: &str| {
        gpu::shutdown();
        println!("gpu-probe: {what}");
        1
    };
    let Ok(conn) = Connection::connect_to_env() else { return fail("no Wayland display") };
    let Ok((globals, mut queue)) = registry_queue_init::<State>(&conn) else { return fail("no registry") };
    let qh = queue.handle();
    let Ok(compositor) = globals.bind::<wl_compositor::WlCompositor, _, _>(&qh, 1..=4, ()) else { return fail("no wl_compositor") };
    let display = conn.backend().display_ptr() as *mut std::ffi::c_void;
    println!("gpu-probe: VK_LOADER_DRIVERS_SELECT={}", std::env::var("VK_LOADER_DRIVERS_SELECT").unwrap_or_else(|_| "(unset)".into()));
    let t0 = Instant::now();
    let info = match gpu::init(Some(gpu::Display(display))) {
        Ok(i) => i,
        Err(e) => return fail(&format!("no GPU ({e}); dotshell would draw on the CPU")),
    };
    println!("gpu-probe: adapter {info} (up in {:.0} ms)", t0.elapsed().as_secs_f64() * 1000.0);
    let surface = compositor.create_surface(&qh, ());
    let mut swap = match unsafe { gpu::Surface::new(display, surface.id().as_ptr() as *mut _) } {
        Ok(s) => s,
        Err(e) => return fail(&format!("no swapchain ({e}); dotshell would draw on the CPU")),
    };
    println!("gpu-probe: swapchain {}", swap.describe());
    let mut l = list::List::new(256, 64);
    let mut times = vec![];
    for i in 0..5u8 {
        l.push(list::Cmd::Fill(Rgba(i * 40, 80, 160, 1.0)));
        let t = Instant::now();
        if let Err(e) = swap.present(&l) {
            return fail(&format!("present {i} failed ({e}); dotshell would read frames back"));
        }
        let _ = conn.flush();
        let _ = queue.dispatch_pending(&mut State);
        times.push(format!("{:.1}", t.elapsed().as_secs_f64() * 1000.0));
    }
    drop(swap);
    gpu::shutdown();
    surface.destroy();
    let _ = conn.roundtrip();
    println!("gpu-probe: ok, 5 frames presented without blocking ({} ms; the first builds pipelines)", times.join(", "));
    0
}
