//! The bar: builds widgets from the config, lays them out, routes events and touches,
//! and redraws only what changed.

use crate::config::{Config, Opts};
use crate::display::Display;
use crate::gfx::Gfx;
use crate::sources::Event;
use crate::widget::{Cx, Phase, Rect, Touch, Widget};
use crate::widgets;
use std::time::Instant;

struct Slot {
    id: String,
    rect: Rect,
    widget: Box<dyn Widget>,
    dirty: bool,
}

struct Overlay {
    slot: Slot,
    was_active: bool,
    was_spilling: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Target { Slot(usize, usize), Overlay(usize) }

/// RUST_BAR_PROF=1: print where frame time goes, once a second.
#[derive(Default)]
struct Prof { on: bool, frames: u32, slots: f32, overlay: f32, present: f32, since: Option<Instant> }

pub struct App {
    prof: Prof,
    layers: Vec<(String, Vec<Slot>)>,
    overlays: Vec<Overlay>,
    layer: usize,
    drawn_layer: Option<usize>,
    capture: Option<Target>,
    pub gfx: Gfx,
    /// What the panel currently shows, to send only changed columns.
    shown: Vec<u8>,
}

impl App {
    pub fn build(cfg: &Config, len: usize) -> Result<App, String> {
        let mut layers = vec![];
        for (name, entries) in &cfg.layers {
            layers.push((name.clone(), layout(cfg, entries, len as f32)?));
        }
        if !layers.iter().any(|l| l.0 == "main") {
            return Err("config needs a [[layers.main]]".into());
        }
        let main = layers.iter().position(|l| l.0 == "main").unwrap();

        let mut overlays = vec![];
        for o in &cfg.overlays {
            let kind = o.str("widget").ok_or("overlay without `widget`")?;
            let cover = o.strs("cover");
            let covered: Vec<&Slot> = layers[main].1.iter().filter(|s| cover.contains(&s.id)).collect();
            let rect = if covered.is_empty() {
                Rect { x: 0.0, w: len as f32 }
            } else {
                let x0 = covered.iter().map(|s| s.rect.x).fold(f32::MAX, f32::min);
                let x1 = covered.iter().map(|s| s.rect.right()).fold(0.0, f32::max);
                Rect { x: x0, w: x1 - x0 }
            };
            let widget = widgets::build(kind, o, cfg)?;
            overlays.push(Overlay { slot: Slot { id: kind.to_string(), rect, widget, dirty: true }, was_active: false, was_spilling: false });
        }
        Ok(App { prof: Prof { on: std::env::var("RUST_BAR_PROF").is_ok(), ..Default::default() }, layers, overlays, layer: main, drawn_layer: None, capture: None, gfx: Gfx::new(len), shown: vec![] })
    }

    pub fn rect_of(&self, id: &str) -> Option<Rect> {
        self.layers.iter().flat_map(|l| &l.1).find(|s| s.id == id).map(|s| s.rect)
    }

    /// Switch layer ("main", "fn", "meta"...); unknown names fall back to main.
    pub fn set_layer(&mut self, name: &str, cx: &mut Cx) {
        let idx = self.layers.iter().position(|l| l.0 == name)
            .or_else(|| self.layers.iter().position(|l| l.0 == "main")).unwrap();
        if idx != self.layer {
            self.cancel_touch(cx);
            self.layer = idx;
        }
    }

    fn all(&mut self) -> impl Iterator<Item = &mut Slot> {
        self.layers.iter_mut().flat_map(|l| l.1.iter_mut()).chain(self.overlays.iter_mut().map(|o| &mut o.slot))
    }

    fn visible(&self) -> impl Iterator<Item = &Slot> {
        self.layers[self.layer].1.iter()
            .chain(self.overlays.iter().filter(|o| self.layer_is_main() && o.slot.widget.active()).map(|o| &o.slot))
    }

    fn layer_is_main(&self) -> bool { self.layers[self.layer].0 == "main" }

    /// Every widget sees every event (hidden layers stay up to date).
    pub fn event(&mut self, ev: &Event, cx: &mut Cx) {
        for s in self.all() {
            if s.widget.event(ev, cx) { s.dirty = true; }
        }
    }

    pub fn tick(&mut self, cx: &mut Cx) {
        for s in self.all() {
            if s.widget.tick(cx) { s.dirty = true; }
        }
    }

    /// Earliest timer among visible widgets (and overlays, whose timeouts always run).
    pub fn deadline(&self) -> Option<Instant> {
        self.layers[self.layer].1.iter().chain(self.overlays.iter().map(|o| &o.slot))
            .filter_map(|s| s.widget.deadline()).min()
    }

    pub fn animating(&self) -> bool {
        self.visible().any(|s| s.widget.animating())
    }

    // --- touch routing: a touch belongs to the widget it started on until it lifts
    pub fn touch(&mut self, down: bool, x: f32, cx: &mut Cx) {
        let target = match (self.capture, down) {
            (Some(t), _) => Some(t),
            (None, true) => self.hit(x),
            (None, false) => None,
        };
        let Some(t) = target else { return };
        let phase = if self.capture.is_none() { Phase::Down } else if down { Phase::Move } else { Phase::Up };
        self.capture = if down { Some(t) } else { None };
        let slot = self.slot_mut(t);
        let local = Touch { phase, x: x - slot.rect.x };
        if slot.widget.touch(local, slot.rect.w, cx) { slot.dirty = true; }
    }

    fn cancel_touch(&mut self, cx: &mut Cx) {
        if let Some(t) = self.capture.take() {
            let slot = self.slot_mut(t);
            if slot.widget.touch(Touch { phase: Phase::Cancel, x: 0.0 }, slot.rect.w, cx) { slot.dirty = true; }
        }
    }

    fn hit(&self, x: f32) -> Option<Target> {
        if self.layer_is_main() {
            if let Some(i) = self.overlays.iter().rposition(|o| o.slot.widget.active() && o.slot.rect.contains(x)) {
                return Some(Target::Overlay(i));
            }
        }
        self.layers[self.layer].1.iter().position(|s| s.rect.contains(x)).map(|i| Target::Slot(self.layer, i))
    }

    fn slot_mut(&mut self, t: Target) -> &mut Slot {
        match t {
            Target::Slot(l, i) => &mut self.layers[l].1[i],
            Target::Overlay(i) => &mut self.overlays[i].slot,
        }
    }

    // --- drawing
    /// Draw what changed and send it to the display. Returns whether anything was sent.
    pub fn render(&mut self, disp: &mut Display, now: Instant) -> bool {
        let mut full = self.drawn_layer != Some(self.layer);
        let main = self.layer_is_main();
        for o in &mut self.overlays {
            let active = main && o.slot.widget.active();
            let spilling = active && o.slot.widget.spill(now);
            // Overlay appeared/went away, or an effect is painting over everything: repaint all.
            if active != o.was_active || spilling || o.was_spilling {
                full = true;
            }
            o.was_active = active;
            o.was_spilling = spilling;
        }
        let mut span: Option<(f32, f32)> = None;
        let mut add = |r: Rect| span = Some(span.map_or((r.x, r.right()), |(a, b)| (a.min(r.x), b.max(r.right()))));
        if full {
            self.gfx.clear(0.0, self.gfx.pix.width() as f32);
            add(Rect { x: 0.0, w: self.gfx.pix.width() as f32 });
        }

        let t0 = Instant::now();
        let mut drawn: Vec<Rect> = vec![];
        let layer = self.layer;
        for s in &mut self.layers[layer].1 {
            if full || s.dirty || s.widget.animating() {
                self.gfx.clear(s.rect.x, s.rect.w);
                self.gfx.set_clip(Some((s.rect.x, s.rect.w)));
                s.widget.draw(&mut self.gfx, s.rect, now);
                self.gfx.reset();
                add(s.rect);
                drawn.push(s.rect);
            }
            s.dirty = false;
        }
        let t1 = Instant::now();
        for o in &mut self.overlays {
            if !o.was_active { continue; }
            let s = &mut o.slot;
            if full || s.dirty || s.widget.animating() || drawn.iter().any(|r| r.overlaps(&s.rect)) {
                let cover = s.widget.cover(now);
                if cover >= 0.999 {
                    self.gfx.clear(s.rect.x, s.rect.w);
                } else if cover > 0.0 {
                    // Widgets beneath were just redrawn (fading needs a full repaint): dim them.
                    self.gfx.alpha = cover;
                    self.gfx.rect(s.rect.x, 0.0, s.rect.w, crate::gfx::H, crate::gfx::Rgb::grey(0.0));
                    self.gfx.reset();
                }
                if !o.was_spilling { self.gfx.set_clip(Some((s.rect.x, s.rect.w))); }
                s.widget.draw(&mut self.gfx, s.rect, now);
                self.gfx.reset();
                add(s.rect);
            }
            s.dirty = false;
        }
        // Hidden layers don't need their dirty flags.
        for (i, l) in self.layers.iter_mut().enumerate() {
            if i != layer { for s in &mut l.1 { s.dirty = false; } }
        }
        self.drawn_layer = Some(layer);
        let t2 = Instant::now();
        // Send the whole redrawn span, unless nothing in it actually changed. (Sending only the
        // changed columns is tempting, but small partial updates wedge the Touch Bar firmware.)
        let span = span.map(|(a, b)| (a.floor().max(0.0) as usize, (b.ceil() as usize).min(disp.length)))
            .filter(|&(a, b)| self.changed(a, b));
        if let Some((a, b)) = span {
            disp.present(self.gfx.pix.data(), a, b);
        }
        if self.prof.on && span.is_some() {
            let p = &mut self.prof;
            p.frames += 1;
            p.slots += (t1 - t0).as_secs_f32();
            p.overlay += (t2 - t1).as_secs_f32();
            p.present += t2.elapsed().as_secs_f32();
            let since = *p.since.get_or_insert(now);
            if now - since >= std::time::Duration::from_secs(1) {
                let f = p.frames as f32;
                eprintln!("prof: {} frames, per frame ms: widgets {:.2} overlay {:.2} present {:.2}",
                          p.frames, p.slots / f * 1e3, p.overlay / f * 1e3, p.present / f * 1e3);
                *p = Prof { on: true, since: Some(now), ..Default::default() };
            }
        }
        span.is_some()
    }

    /// Force a full repaint next render (after the bar was off, etc.).
    pub fn invalidate(&mut self) {
        self.drawn_layer = None;
        self.shown.clear();
    }

    /// Whether columns [a, b) differ from what the panel shows; remembers the new image.
    fn changed(&mut self, a: usize, b: usize) -> bool {
        let data = self.gfx.pix.data();
        let w = self.gfx.pix.width() as usize;
        if self.shown.len() != data.len() {
            self.shown = data.to_vec();
            return true;
        }
        let mut differs = false;
        for y in 0..self.gfx.pix.height() as usize {
            let r = y * w * 4 + a * 4..y * w * 4 + b * 4;
            if data[r.clone()] != self.shown[r.clone()] {
                differs = true;
                self.shown[r.clone()].copy_from_slice(&data[r]);
            }
        }
        differs
    }
}

/// Place a layer's widgets left to right: fixed widths first, the rest share what's left.
fn layout(cfg: &Config, entries: &[toml::Table], len: f32) -> Result<Vec<Slot>, String> {
    let gap = cfg.bar.gap;
    let fixed: f32 = entries.iter().filter_map(|e| e.num("width")).sum();
    let flexible = entries.iter().filter(|e| e.num("width").is_none()).count();
    let spare = (len - fixed - gap * (entries.len().saturating_sub(1)) as f32).max(0.0);
    let share = if flexible > 0 { spare / flexible as f32 } else { 0.0 };
    let mut x = 0.0;
    let mut slots = vec![];
    for e in entries {
        let kind = e.str("widget").ok_or("layer entry without `widget`")?;
        let id = e.str("id").unwrap_or(kind).to_string();
        let w = e.num("width").unwrap_or(share).min(len - x).max(0.0);
        let widget = widgets::build(kind, e, cfg).map_err(|err| format!("{id}: {err}"))?;
        slots.push(Slot { id, rect: Rect { x, w }, widget, dirty: true });
        x += w + gap;
    }
    Ok(slots)
}
