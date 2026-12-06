//! Widget registry: maps the `widget = "..."` names in the config to implementations.
//! To add a widget: write a module implementing `Widget`, then add it to `build`.

mod battery;
mod desktops;
mod flex;
mod keys;
mod media;
mod notifications;
mod shortcuts;
mod stats;

use crate::config::Config;
use crate::gfx::Gfx;
use crate::widget::{Rect, Widget};
use std::time::Instant;

pub fn build(kind: &str, opts: &toml::Table, cfg: &Config) -> Result<Box<dyn Widget>, String> {
    Ok(match kind {
        "battery" => Box::new(battery::Battery::new(opts)),
        "desktops" => Box::new(desktops::Desktops::new(opts)),
        "keys" => Box::new(keys::Keys::new(opts)?),
        "media" => Box::new(media::Media::new()),
        "flex" => Box::new(flex::Flex::new()),
        "stats" => Box::new(stats::Stats::new(opts)),
        "shortcuts" => Box::new(shortcuts::Shortcuts::new(&cfg.shortcuts)),
        "notifications" => Box::new(notifications::Notifications::new(opts)),
        "spacer" => Box::new(Spacer),
        other => return Err(format!("unknown widget {other:?}")),
    })
}

struct Spacer;

impl Widget for Spacer {
    fn draw(&mut self, _: &mut Gfx, _: Rect, _: Instant) {}
}

/// Index of the button under `x` when `n` buttons share width `w` with `gap` between them.
pub fn button_at(x: f32, n: usize, w: f32, margin: f32, gap: f32) -> Option<usize> {
    if n == 0 { return None; }
    let bw = (w - 2.0 * margin - gap * (n as f32 - 1.0)) / n as f32;
    let i = ((x - margin + gap / 2.0) / (bw + gap)).floor();
    (i >= 0.0 && (i as usize) < n).then_some(i as usize)
}

/// Left edge and width of button `i` of `n`, relative to the widget.
pub fn button_span(i: usize, n: usize, w: f32, margin: f32, gap: f32) -> (f32, f32) {
    let bw = (w - 2.0 * margin - gap * (n as f32 - 1.0)) / n as f32;
    (margin + i as f32 * (bw + gap), bw)
}
