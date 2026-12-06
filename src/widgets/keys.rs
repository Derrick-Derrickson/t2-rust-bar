//! A row of keys (F-keys, volume, brightness, media...) pressed through the key helper.
//! Options: keys = ["f1", "mute", ...] (names from src/keys.rs).

use super::{button_at, button_span};
use crate::config::Opts;
use crate::gfx::{Gfx, Rgb, H};
use crate::widget::{Cmd, Cx, Phase, Rect, Touch, Widget};
use std::time::Instant;

const MARGIN: f32 = 2.0;
const GAP: f32 = 6.0;

pub struct Keys {
    keys: Vec<(String, u16)>,
    pressed: Option<usize>,
}

impl Keys {
    pub fn new(o: &toml::Table) -> Result<Self, String> {
        let keys = o.strs("keys").into_iter()
            .map(|k| crate::keys::code(&k).map(|c| (k.clone(), c)).ok_or(format!("unknown key {k:?}")))
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Keys { keys, pressed: None })
    }
}

impl Widget for Keys {
    fn touch(&mut self, t: Touch, w: f32, cx: &mut Cx) -> bool {
        match t.phase {
            Phase::Down => {
                self.pressed = button_at(t.x, self.keys.len(), w, MARGIN, GAP);
                if let Some(i) = self.pressed {
                    cx.cmds.push(Cmd::Key { code: self.keys[i].1, down: true });
                }
            }
            Phase::Up | Phase::Cancel => {
                if let Some(i) = self.pressed.take() {
                    cx.cmds.push(Cmd::Key { code: self.keys[i].1, down: false });
                }
            }
            Phase::Move => return false,
        }
        true
    }

    fn draw(&mut self, g: &mut Gfx, r: Rect, _: Instant) {
        let n = self.keys.len();
        for (i, (name, _)) in self.keys.iter().enumerate() {
            let (x, w) = button_span(i, n, r.w, MARGIN, GAP);
            let bg = if self.pressed == Some(i) { Rgb::grey(0.42) } else { Rgb::grey(0.16) };
            g.rrect(r.x + x, 4.0, w, H - 8.0, 9.0, bg);
            let (cx, cy) = (r.x + x + w / 2.0, H / 2.0);
            if !g.icon(name, cx, cy, 30.0, Rgb::grey(0.92)) {
                g.text_centered(&name.to_uppercase(), cx, cy, 18.0, true, Rgb::grey(0.92), w - 4.0);
            }
        }
    }
}
