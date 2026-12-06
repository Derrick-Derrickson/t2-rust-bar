//! Touch Bar backlight (0 = off, 1 = dim, 2 = full), set through systemd-logind so no root is needed.

use zbus::blocking::Connection;

const DEVICE: &str = "appletb_backlight";

pub struct Backlight {
    bus: Option<Connection>,
    current: Option<u32>,
}

impl Backlight {
    pub fn new() -> Self {
        let bus = crate::bus::system().map_err(|e| eprintln!("rust-bar: system bus: {e}")).ok();
        Backlight { bus, current: None }
    }

    pub fn set(&mut self, level: u32) {
        if self.current == Some(level) {
            return;
        }
        let via_logind = self.bus.as_ref().map(|bus| {
            bus.call_method(Some("org.freedesktop.login1"), "/org/freedesktop/login1/session/auto",
                            Some("org.freedesktop.login1.Session"), "SetBrightness",
                            &("backlight", DEVICE, level))
        });
        match via_logind {
            Some(Ok(_)) => {}
            other => {
                // Fall back to sysfs (works if running as root).
                let path = format!("/sys/class/backlight/{DEVICE}/brightness");
                if let Err(e) = std::fs::write(&path, level.to_string()) {
                    if let Some(Err(le)) = other {
                        eprintln!("rust-bar: backlight: logind: {le}; sysfs: {e}");
                    }
                }
            }
        }
        self.current = Some(level);
    }
}
