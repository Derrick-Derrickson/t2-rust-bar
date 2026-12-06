//! Battery: an upright icon filled to the charge level with the percentage inside, and a bolt while charging.
//! Re-reads sysfs every `interval` seconds (default 15), only while the bar is lit.

use crate::config::Opts;
use crate::gfx::{Gfx, Rgb, H};
use crate::widget::{Cx, Rect, Widget};
use std::fs;
use std::path::PathBuf;
use std::time::{Duration, Instant};

pub struct Battery {
    dir: Option<PathBuf>,
    percent: Option<u32>,
    charging: bool,
    plugged: bool,
    interval: Duration,
    last: Instant,
}

fn find_battery() -> Option<PathBuf> {
    fs::read_dir("/sys/class/power_supply").ok()?.flatten().map(|e| e.path())
        .find(|p| fs::read_to_string(p.join("type")).is_ok_and(|t| t.trim() == "Battery"))
}

impl Battery {
    pub fn new(o: &toml::Table) -> Self {
        let mut b = Battery {
            dir: find_battery(), percent: None, charging: false, plugged: false,
            interval: Duration::from_secs_f32(o.num("interval").unwrap_or(15.0).max(1.0)),
            last: Instant::now(),
        };
        b.read();
        b
    }

    /// Returns true if anything visible changed.
    fn read(&mut self) -> bool {
        let Some(dir) = &self.dir else { return false };
        let get = |f: &str| fs::read_to_string(dir.join(f)).map(|s| s.trim().to_string()).ok();
        let percent = get("capacity").and_then(|c| c.parse().ok());
        let status = get("status").unwrap_or_default();
        let charging = status == "Charging";
        let plugged = charging || status == "Full" || status == "Not charging";
        let changed = (percent, charging, plugged) != (self.percent, self.charging, self.plugged);
        (self.percent, self.charging, self.plugged) = (percent, charging, plugged);
        changed
    }
}

impl Widget for Battery {
    fn deadline(&self) -> Option<Instant> {
        self.dir.as_ref().map(|_| self.last + self.interval)
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        if cx.now < self.last + self.interval { return false; }
        self.last = cx.now;
        self.read()
    }

    fn draw(&mut self, g: &mut Gfx, r: Rect, _: Instant) {
        let Some(p) = self.percent else {
            g.text_centered("no battery", r.x + r.w / 2.0, H / 2.0, 13.0, false, Rgb::grey(0.5), r.w);
            return;
        };
        let level = p.min(100) as f32 / 100.0;
        let colour = if self.plugged { Rgb(0.35, 0.95, 0.45) }
            else if p <= 10 { Rgb(1.0, 0.3, 0.25) }
            else if p <= 20 { Rgb(1.0, 0.65, 0.15) }
            else { Rgb::grey(0.85) };

        // Slim upright battery: nub on top, filling from the bottom.
        let (bw, bh) = (26.0f32.min(r.w - 2.0), 50.0);
        let (bx, by) = (r.x + (r.w - bw) / 2.0, 7.0);
        let cx = bx + bw / 2.0;
        g.rrect(cx - 5.0, by - 4.0, 10.0, 5.0, 1.5, Rgb::grey(0.85));
        g.rrect(bx, by, bw, bh, 5.0, Rgb::grey(0.85));
        g.rrect(bx + 1.5, by + 1.5, bw - 3.0, bh - 3.0, 4.0, Rgb::BLACK);
        let inner = bh - 6.0;
        let fill = (inner * level).max(if level > 0.0 { 3.0 } else { 0.0 });
        let fill_top = by + 3.0 + inner - fill;
        g.rrect(bx + 3.0, fill_top, bw - 6.0, fill, 2.5, colour);

        // The number, with a bolt underneath while charging. Text is black where it sits on
        // the fill and white above it, so it stays readable at any level.
        let ink = move |size: f32, base: f32| move |v: f32| {
            let y = base - size * 0.75 * (1.0 - v);
            if y >= fill_top { Rgb::BLACK } else { Rgb::WHITE }
        };
        let num = p.to_string();
        let size = if p >= 100 { 11.0 } else { 14.0 };
        // Centred in the body, or nudged up to leave room for the charging bolt.
        let base = if self.charging { by + 27.0 } else { by + bh / 2.0 + size * 0.36 };
        let w = g.text_width(&num, size, true);
        g.text_fx(&num, cx - w / 2.0, base, size, true, 0.0, &ink(size, base), bw);
        if self.charging {
            let (bxc, cy) = (cx, by + 38.0);
            let bolt = [(bxc + 1.5, cy - 7.0), (bxc - 4.5, cy + 1.0), (bxc - 0.5, cy + 1.0),
                        (bxc - 1.5, cy + 7.0), (bxc + 4.5, cy - 1.0), (bxc + 0.5, cy - 1.0)];
            let c = if cy >= fill_top { Rgb::BLACK } else { Rgb(1.0, 0.9, 0.2) };
            g.poly(&bolt, c);
        }
    }
}
