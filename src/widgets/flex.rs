//! The flex zone: shows items other programs drop into $XDG_RUNTIME_DIR/rust-bar/flex/
//! (see sources/watch.rs and `rust-bar flex --help`). Newest item shows; tap to cycle.

use crate::gfx::{Gfx, Rgb, H};
use crate::sources::{Event, FlexItem};
use crate::widget::{Cx, Phase, Rect, Touch, Widget};
use std::time::Instant;

pub struct Flex {
    items: Vec<FlexItem>, // newest last
    shown: Option<String>,
}

impl Flex {
    pub fn new() -> Self {
        Flex { items: vec![], shown: None }
    }

    fn current(&self) -> Option<&FlexItem> {
        self.shown.as_ref().and_then(|n| self.items.iter().find(|i| &i.name == n)).or(self.items.last())
    }
}

impl Widget for Flex {
    fn event(&mut self, ev: &Event, _: &mut Cx) -> bool {
        match ev {
            Event::FlexSet(item) => {
                self.items.retain(|i| i.name != item.name);
                self.items.push(item.clone());
                self.shown = Some(item.name.clone()); // updates come to the front
            }
            Event::FlexRemove(name) => {
                self.items.retain(|i| &i.name != name);
                if self.shown.as_ref() == Some(name) { self.shown = None; }
            }
            _ => return false,
        }
        true
    }

    fn deadline(&self) -> Option<Instant> {
        self.items.iter().filter_map(|i| i.expires).min()
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        let n = self.items.len();
        self.items.retain(|i| i.expires.is_none_or(|e| e > cx.now));
        n != self.items.len()
    }

    fn touch(&mut self, t: Touch, _: f32, _: &mut Cx) -> bool {
        if t.phase != Phase::Up || self.items.len() < 2 { return false; }
        let cur = self.current().map(|c| c.name.clone());
        let idx = self.items.iter().position(|i| Some(&i.name) == cur.as_ref()).unwrap_or(0);
        self.shown = Some(self.items[(idx + 1) % self.items.len()].name.clone());
        true
    }

    fn draw(&mut self, g: &mut Gfx, r: Rect, _: Instant) {
        let Some(item) = self.current().cloned() else { return };
        let accent = item.color.unwrap_or(Rgb(0.35, 0.75, 1.0));
        let mut x = r.x;
        let has_text = item.text.is_some() || item.progress.is_some();
        if let Some(img) = &item.image {
            if has_text {
                // Image on the left at the bar's height, text beside it.
                let w = (img.width() as f32 * H / img.height() as f32).min(r.w / 2.0);
                g.image(img, x, 0.0, w, H);
                x += w + 8.0;
            } else {
                g.image(img, r.x, 0.0, r.w, H);
            }
        }
        let tw = r.right() - x - 4.0;
        match (&item.text, item.progress) {
            (Some(t), Some(p)) => {
                g.text(t, x, 25.0, 16.0, true, Rgb::WHITE, tw);
                g.rrect(x, 35.0, tw, 10.0, 5.0, Rgb::grey(0.22));
                g.rrect(x, 35.0, (tw * p).max(10.0), 10.0, 5.0, accent);
            }
            (Some(t), None) => { g.text(t, x, 36.0, 17.0, true, Rgb::WHITE, tw); }
            (None, Some(p)) => {
                g.rrect(x, 22.0, tw, 16.0, 8.0, Rgb::grey(0.22));
                g.rrect(x, 22.0, (tw * p).max(16.0), 16.0, 8.0, accent);
            }
            (None, None) => {}
        }
        // One dot per item when there's more than one.
        if self.items.len() > 1 {
            let cur = self.items.iter().position(|i| i.name == item.name).unwrap_or(0);
            for i in 0..self.items.len() {
                let dx = r.right() - 8.0 - (self.items.len() - 1 - i) as f32 * 9.0;
                g.circle(dx, H - 5.0, 2.5, Rgb::grey(if i == cur { 0.9 } else { 0.35 }));
            }
        }
    }
}
