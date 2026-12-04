// hyprland_focus_grab_v1: while a dropdown is open, a click anywhere outside
// the bar and the dropdown clears the grab, and we close the dropdown.
#![allow(dead_code, non_upper_case_globals, non_camel_case_types, unused_imports, clippy::all)]
pub mod client {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/hyprland-focus-grab-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/hyprland-focus-grab-v1.xml");
}
pub use client::hyprland_focus_grab_manager_v1::HyprlandFocusGrabManagerV1 as Manager;
pub use client::hyprland_focus_grab_v1::{Event, HyprlandFocusGrabV1 as Grab};
