// hyprland_lock_notify_v1: Hyprland says when the session locks (once the
// lock is on every screen) and unlocks. What must not outlive a lock hears
// it here (contact/).
#![allow(dead_code, non_upper_case_globals, non_camel_case_types, unused_imports, clippy::all)]
pub mod client {
    use wayland_client;
    use wayland_client::protocol::*;
    pub mod __interfaces {
        use wayland_client::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocols/hyprland-lock-notify-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("protocols/hyprland-lock-notify-v1.xml");
}
pub use client::hyprland_lock_notification_v1::{Event, HyprlandLockNotificationV1 as Notification};
pub use client::hyprland_lock_notifier_v1::HyprlandLockNotifierV1 as Notifier;
