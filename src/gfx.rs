//! Drawing toolkit shared by all widgets. Everything is in bar coordinates:
//! x along the bar (0..2008), y down (0..60).
//!
//! State that applies to every drawing call until changed:
//!   `alpha` (0..1), `blend` (e.g. Screen for glows) and the clip set by the app per widget.

use fontdue::{Font, FontSettings, Metrics};
use std::collections::HashMap;
use std::sync::Arc;
use tiny_skia::{
    BlendMode, Color, FillRule, FilterQuality, LineCap, LineJoin, Mask, Paint, Path, PathBuilder, Pixmap,
    PixmapPaint, Rect as SkRect, Stroke, Transform,
};

pub const H: f32 = 60.0;

const REGULAR: &[u8] = include_bytes!("../assets/fonts/NotoSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../assets/fonts/NotoSans-Bold.ttf");

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgb(pub f32, pub f32, pub f32);

impl Rgb {
    pub const BLACK: Rgb = Rgb(0.0, 0.0, 0.0);
    pub const WHITE: Rgb = Rgb(1.0, 1.0, 1.0);
    pub fn grey(v: f32) -> Rgb { Rgb(v, v, v) }
    pub fn hsv(h: f32, s: f32, v: f32) -> Rgb {
        let f = |n: f32| {
            let k = (n + h.rem_euclid(1.0) * 6.0) % 6.0;
            v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)
        };
        Rgb(f(5.0), f(3.0), f(1.0))
    }
    /// "#rrggbb"
    pub fn hex(s: &str) -> Option<Rgb> {
        let s = s.trim_start_matches('#');
        if s.len() != 6 { return None; }
        let p = |i| u8::from_str_radix(&s[i..i + 2], 16).ok().map(|v| v as f32 / 255.0);
        Some(Rgb(p(0)?, p(2)?, p(4)?))
    }
    pub fn mix(self, o: Rgb, t: f32) -> Rgb {
        Rgb(self.0 + (o.0 - self.0) * t, self.1 + (o.1 - self.1) * t, self.2 + (o.2 - self.2) * t)
    }
    pub fn scale(self, k: f32) -> Rgb { Rgb(self.0 * k, self.1 * k, self.2 * k) }
    fn color(self, a: f32) -> Color {
        Color::from_rgba(self.0.clamp(0.0, 1.0), self.1.clamp(0.0, 1.0), self.2.clamp(0.0, 1.0), a.clamp(0.0, 1.0)).unwrap()
    }
}

pub struct Gfx {
    pub pix: Pixmap,
    /// Opacity for everything drawn (0..1).
    pub alpha: f32,
    /// How colours combine with what's there; `BlendMode::Screen` or `Plus` for glowing effects.
    pub blend: BlendMode,
    clip: Option<(i32, i32)>,
    masks: HashMap<(i32, i32, u32), Mask>,
    regular: Font,
    bold: Font,
    glyphs: HashMap<(char, u32, bool), (Metrics, Vec<u8>)>,
}

impl Gfx {
    pub fn new(len: usize) -> Self {
        Gfx {
            pix: Pixmap::new(len as u32, H as u32).expect("pixmap"),
            alpha: 1.0,
            blend: BlendMode::SourceOver,
            clip: None,
            masks: HashMap::new(),
            regular: Font::from_bytes(REGULAR, FontSettings::default()).expect("font"),
            bold: Font::from_bytes(BOLD, FontSettings::default()).expect("font"),
            glyphs: HashMap::new(),
        }
    }

    pub fn width(&self) -> f32 { self.pix.width() as f32 }

    /// Restrict drawing to x in [x, x+w) (the app sets this to each widget's rect).
    pub fn set_clip(&mut self, span: Option<(f32, f32)>) {
        self.clip = span.map(|(x, w)| (x.floor() as i32, (x + w).ceil() as i32));
        if let Some((a, b)) = self.clip {
            let key = (a, b, self.pix.width());
            if !self.masks.contains_key(&key) {
                if self.masks.len() > 64 { self.masks.clear(); }
                let mut m = Mask::new(self.pix.width(), self.pix.height()).expect("mask");
                if let Some(r) = SkRect::from_ltrb(a as f32, 0.0, b as f32, H) {
                    m.fill_path(&PathBuilder::from_rect(r), FillRule::Winding, false, Transform::identity());
                }
                self.masks.insert(key, m);
            }
        }
    }

    /// Reset alpha and blend (not the clip).
    pub fn reset_style(&mut self) {
        self.alpha = 1.0;
        self.blend = BlendMode::SourceOver;
    }

    /// Reset alpha, blend and clip to defaults.
    pub fn reset(&mut self) {
        self.alpha = 1.0;
        self.blend = BlendMode::SourceOver;
        self.clip = None;
    }

    fn paint(&self, c: Rgb) -> Paint<'static> {
        let mut p = Paint::default();
        p.set_color(c.color(self.alpha));
        p.anti_alias = true;
        p.blend_mode = self.blend;
        p
    }

    fn fill(&mut self, path: &Path, paint: &Paint) {
        let w = self.pix.width();
        let mask = self.clip.and_then(|(a, b)| self.masks.get(&(a, b, w)));
        self.pix.fill_path(path, paint, FillRule::Winding, Transform::identity(), mask);
    }

    /// Opaque black, ignoring alpha/blend/clip.
    pub fn clear(&mut self, x: f32, w: f32) {
        if let Some(r) = SkRect::from_xywh(x, 0.0, w.max(0.0), H) {
            let mut p = Paint::default();
            p.set_color(Color::BLACK);
            self.pix.fill_rect(r, &p, Transform::identity(), None);
        }
    }

    pub fn rect(&mut self, x: f32, y: f32, w: f32, h: f32, c: Rgb) {
        if let Some(r) = SkRect::from_xywh(x, y, w.max(0.0), h.max(0.0)) {
            let mut p = self.paint(c);
            p.anti_alias = false;
            let w = self.pix.width();
            let mask = self.clip.and_then(|(a, b)| self.masks.get(&(a, b, w)));
            self.pix.fill_rect(r, &p, Transform::identity(), mask);
        }
    }

    pub fn rrect(&mut self, x: f32, y: f32, w: f32, h: f32, r: f32, c: Rgb) {
        if w <= 0.0 || h <= 0.0 { return; }
        let r = r.min(w / 2.0).min(h / 2.0);
        let (x1, y1) = (x + w, y + h);
        let k = 0.5523 * r;
        let mut pb = PathBuilder::new();
        pb.move_to(x + r, y);
        pb.line_to(x1 - r, y);
        pb.cubic_to(x1 - r + k, y, x1, y + r - k, x1, y + r);
        pb.line_to(x1, y1 - r);
        pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
        pb.line_to(x + r, y1);
        pb.cubic_to(x + r - k, y1, x, y1 - r + k, x, y1 - r);
        pb.line_to(x, y + r);
        pb.cubic_to(x, y + r - k, x + r - k, y, x + r, y);
        pb.close();
        if let Some(path) = pb.finish() {
            let p = self.paint(c);
            self.fill(&path, &p);
        }
    }

    pub fn poly(&mut self, pts: &[(f32, f32)], c: Rgb) {
        let mut pb = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
        }
        pb.close();
        if let Some(path) = pb.finish() {
            let p = self.paint(c);
            self.fill(&path, &p);
        }
    }

    pub fn circle(&mut self, cx: f32, cy: f32, r: f32, c: Rgb) {
        if r <= 0.0 { return; }
        if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
            let p = self.paint(c);
            self.fill(&path, &p);
        }
    }

    /// A soft glowing dot: bright in the middle fading out to radius `r`.
    /// Three stacked solid circles approximate a radial falloff and are much cheaper than a gradient.
    pub fn glow(&mut self, cx: f32, cy: f32, r: f32, c: Rgb) {
        if r <= 0.5 { return; }
        let a = self.alpha;
        for (rad, k) in [(1.0, 0.22), (0.62, 0.35), (0.3, 0.6)] {
            self.alpha = a * k;
            self.circle(cx, cy, r * rad, c);
        }
        self.alpha = a;
    }

    pub fn line(&mut self, pts: &[(f32, f32)], width: f32, c: Rgb) {
        let mut pb = PathBuilder::new();
        for (i, &(x, y)) in pts.iter().enumerate() {
            if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
        }
        if let Some(path) = pb.finish() {
            let stroke = Stroke { width, line_cap: LineCap::Round, line_join: LineJoin::Round, ..Default::default() };
            let p = self.paint(c);
            let w = self.pix.width();
            let mask = self.clip.and_then(|(a, b)| self.masks.get(&(a, b, w)));
            self.pix.stroke_path(&path, &p, &stroke, Transform::identity(), mask);
        }
    }

    /// A glowing beam: wide faint halo, mid glow and a white-hot core (uses Screen blending).
    pub fn beam(&mut self, pts: &[(f32, f32)], width: f32, c: Rgb) {
        let (a, b) = (self.alpha, self.blend);
        self.blend = BlendMode::Screen;
        self.alpha = a * 0.25;
        self.line(pts, width * 4.0, c);
        self.alpha = a * 0.6;
        self.line(pts, width * 2.0, c);
        self.alpha = a;
        self.line(pts, width * 0.7, c.mix(Rgb::WHITE, 0.75));
        self.blend = b;
    }

    pub fn arc(&mut self, cx: f32, cy: f32, r: f32, a0: f32, a1: f32, width: f32, c: Rgb) {
        let n = 12;
        let pts: Vec<_> = (0..=n).map(|i| {
            let a = a0 + (a1 - a0) * i as f32 / n as f32;
            (cx + r * a.cos(), cy + r * a.sin())
        }).collect();
        self.line(&pts, width, c);
    }

    /// Filled area chart of `data` (each 0..1), newest on the right.
    pub fn sparkline(&mut self, data: &[f32], x: f32, y: f32, w: f32, h: f32, c: Rgb) {
        if data.len() < 2 { return; }
        let step = w / (data.len() - 1) as f32;
        let mut pts = vec![(x, y + h)];
        pts.extend(data.iter().enumerate().map(|(i, v)| (x + i as f32 * step, y + h - v.clamp(0.0, 1.0) * h)));
        pts.push((x + w, y + h));
        self.poly(&pts, c.scale(0.45));
        self.line(&pts[1..pts.len() - 1], 1.5, c);
    }

    /// Line-only chart of `data` (each 0..1), newest on the right.
    pub fn trace(&mut self, data: &[f32], x: f32, y: f32, w: f32, h: f32, c: Rgb) {
        if data.len() < 2 { return; }
        let step = w / (data.len() - 1) as f32;
        let pts: Vec<_> = data.iter().enumerate().map(|(i, v)| (x + i as f32 * step, y + h - v.clamp(0.0, 1.0) * h)).collect();
        self.line(&pts, 1.8, c);
    }

    /// Draw `img` scaled to fit inside the box, centred.
    pub fn image(&mut self, img: &Arc<Pixmap>, x: f32, y: f32, w: f32, h: f32) {
        let s = (w / img.width() as f32).min(h / img.height() as f32);
        let (dw, dh) = (img.width() as f32 * s, img.height() as f32 * s);
        let t = Transform::from_row(s, 0.0, 0.0, s, x + (w - dw) / 2.0, y + (h - dh) / 2.0);
        self.pixmap(img, t);
    }

    /// Draw a pixmap with any transform, honouring alpha, blend and clip.
    pub fn pixmap(&mut self, img: &Pixmap, t: Transform) {
        let plain = t.sx == 1.0 && t.sy == 1.0 && t.kx == 0.0 && t.ky == 0.0 && t.tx.fract() == 0.0 && t.ty.fract() == 0.0
            && self.alpha >= 1.0 && self.blend == BlendMode::SourceOver;
        if plain {
            self.blit(img, t.tx as i32, t.ty as i32);
            return;
        }
        let integer = t.sx == 1.0 && t.sy == 1.0 && t.kx == 0.0 && t.ky == 0.0 && t.tx.fract() == 0.0 && t.ty.fract() == 0.0;
        let quality = if integer { FilterQuality::Nearest } else { FilterQuality::Bilinear };
        let paint = PixmapPaint { quality, opacity: self.alpha, blend_mode: self.blend };
        let w = self.pix.width();
        let mask = self.clip.and_then(|(a, b)| self.masks.get(&(a, b, w)));
        self.pix.draw_pixmap(0, 0, img.as_ref(), &paint, t, mask);
    }

    /// Straight premultiplied "over" copy at an integer offset, clipped to the clip span.
    fn blit(&mut self, img: &Pixmap, ox: i32, oy: i32) {
        let (pw, ph) = (self.pix.width() as i32, self.pix.height() as i32);
        let (cx0, cx1) = self.clip.unwrap_or((0, pw));
        let x0 = ox.max(cx0).max(0);
        let x1 = (ox + img.width() as i32).min(cx1).min(pw);
        if x0 >= x1 { return; }
        let (src, iw) = (img.data(), img.width() as i32);
        let dst = self.pix.data_mut();
        for y in oy.max(0)..(oy + img.height() as i32).min(ph) {
            let s = (((y - oy) * iw + (x0 - ox)) * 4) as usize;
            let d = ((y * pw + x0) * 4) as usize;
            let n = ((x1 - x0) * 4) as usize;
            for (sp, dp) in src[s..s + n].chunks_exact(4).zip(dst[d..d + n].chunks_exact_mut(4)) {
                match sp[3] {
                    255 => dp.copy_from_slice(sp),
                    0 => {}
                    a => {
                        let k = 255 - a as u16;
                        for i in 0..4 { dp[i] = sp[i].saturating_add(((dp[i] as u16 * k + 127) / 255) as u8); }
                    }
                }
            }
        }
    }

    /// Draw something into a separate pixmap (sized w x 60, at x = 0..w) instead of the bar.
    pub fn offscreen(&mut self, w: u32, f: impl FnOnce(&mut Gfx)) -> Pixmap {
        let mut off = Pixmap::new(w.max(1), H as u32).expect("pixmap");
        std::mem::swap(&mut self.pix, &mut off);
        let saved = (self.alpha, self.blend, self.clip);
        self.reset();
        f(self);
        (self.alpha, self.blend, self.clip) = saved;
        std::mem::swap(&mut self.pix, &mut off);
        off
    }

    fn glyph(&mut self, ch: char, size: f32, bold: bool) -> &(Metrics, Vec<u8>) {
        let key = (ch, (size * 2.0).round() as u32, bold);
        if !self.glyphs.contains_key(&key) {
            if self.glyphs.len() > 4000 { self.glyphs.clear(); }
            let font = if bold { &self.bold } else { &self.regular };
            let g = font.rasterize(ch, key.1 as f32 / 2.0);
            self.glyphs.insert(key, g);
        }
        &self.glyphs[&key]
    }

    pub fn text_width(&mut self, s: &str, size: f32, bold: bool) -> f32 {
        s.chars().map(|c| self.glyph(c, size, bold).0.advance_width).sum()
    }

    /// Draw text with its baseline at `y`, cut with "…" to fit `max_w`. Returns the width drawn.
    pub fn text(&mut self, s: &str, x: f32, y: f32, size: f32, bold: bool, c: Rgb, max_w: f32) -> f32 {
        self.text_fx(s, x, y, size, bold, 0.0, &|_| c, max_w)
    }

    /// Text with a slant (`shear`, e.g. 0.25 for italic) and a vertical colour gradient:
    /// `fill(v)` gives the colour at v = 0 (top of the glyph box) .. 1 (baseline).
    #[allow(clippy::too_many_arguments)]
    pub fn text_fx(&mut self, s: &str, x: f32, y: f32, size: f32, bold: bool, shear: f32,
                   fill: &dyn Fn(f32) -> Rgb, max_w: f32) -> f32 {
        let mut s: String = s.chars().filter(|c| !c.is_control()).collect();
        if self.text_width(&s, size, bold) > max_w {
            let ell = self.text_width("…", size, bold);
            while !s.is_empty() && self.text_width(&s, size, bold) + ell > max_w {
                s.pop();
            }
            s = s.trim_end().to_string() + "…";
        }
        let mut pen = x;
        let (pw, ph) = (self.pix.width() as i32, self.pix.height() as i32);
        let (cx0, cx1) = self.clip.unwrap_or((0, pw));
        let alpha = self.alpha;
        let top_y = y - size * 0.75;
        for ch in s.chars() {
            let (m, cov) = self.glyph(ch, size, bold).clone();
            let left = pen + m.xmin as f32;
            let top = (y - m.ymin as f32 - m.height as f32).round() as i32;
            let data = self.pix.data_mut();
            for gy in 0..m.height as i32 {
                let py = top + gy;
                if py < 0 || py >= ph { continue; }
                let v = ((py as f32 - top_y) / (y - top_y)).clamp(0.0, 1.0);
                let c = fill(v);
                let slant = (y - py as f32) * shear;
                for gx in 0..m.width as i32 {
                    let px = (left + slant).round() as i32 + gx;
                    if px < cx0.max(0) || px >= cx1.min(pw) { continue; }
                    let a = cov[(gy * m.width as i32 + gx) as usize] as f32 / 255.0 * alpha;
                    if a == 0.0 { continue; }
                    let p = ((py * pw + px) * 4) as usize;
                    for (i, v) in [c.0, c.1, c.2].into_iter().enumerate() {
                        data[p + i] = (v.clamp(0.0, 1.0) * 255.0 * a + data[p + i] as f32 * (1.0 - a)).round() as u8;
                    }
                }
            }
            pen += m.advance_width;
        }
        pen - x
    }

    /// Text centred on (cx, cy), using the cap height for vertical centring.
    pub fn text_centered(&mut self, s: &str, cx: f32, cy: f32, size: f32, bold: bool, c: Rgb, max_w: f32) {
        let w = self.text_width(s, size, bold).min(max_w);
        let cap = size * 0.714;
        self.text(s, cx - w / 2.0, cy + cap / 2.0, size, bold, c, max_w);
    }

    /// Simple vector icons. Returns false for unknown names (callers then show text).
    pub fn icon(&mut self, name: &str, cx: f32, cy: f32, s: f32, c: Rgb) -> bool {
        let u = s / 24.0; // icons are designed on a 24-unit grid
        let p = |x: f32, y: f32| (cx + (x - 12.0) * u, cy + (y - 12.0) * u);
        match name {
            "play" => self.poly(&[p(7.0, 4.0), p(20.0, 12.0), p(7.0, 20.0)], c),
            "pause" => {
                let (a, b) = (p(6.0, 4.0), p(18.0, 20.0));
                self.rrect(a.0, a.1, 4.0 * u, b.1 - a.1, u, c);
                self.rrect(b.0 - 4.0 * u, a.1, 4.0 * u, b.1 - a.1, u, c);
            }
            "next" | "previous" => {
                let f = if name == "next" { 1.0 } else { -1.0 };
                let q = |x: f32, y: f32| p(12.0 + (x - 12.0) * f, y);
                self.poly(&[q(4.0, 5.0), q(12.0, 12.0), q(4.0, 19.0)], c);
                self.poly(&[q(11.0, 5.0), q(19.0, 12.0), q(11.0, 19.0)], c);
                let (a, _) = (q(19.5, 5.0), 0);
                self.rect(if f > 0.0 { a.0 } else { a.0 - 2.0 * u }, a.1, 2.0 * u, 14.0 * u, c);
            }
            "play_pause" => {
                self.poly(&[p(3.0, 6.0), p(12.0, 12.0), p(3.0, 18.0)], c);
                let a = p(14.0, 6.0);
                self.rect(a.0, a.1, 2.5 * u, 12.0 * u, c);
                self.rect(a.0 + 5.0 * u, a.1, 2.5 * u, 12.0 * u, c);
            }
            "mute" | "volume_down" | "volume_up" => {
                self.poly(&[p(3.0, 9.0), p(7.0, 9.0), p(12.0, 4.0), p(12.0, 20.0), p(7.0, 15.0), p(3.0, 15.0)], c);
                let (ox, oy) = p(12.0, 12.0);
                match name {
                    "mute" => {
                        self.line(&[p(15.5, 9.0), p(21.0, 15.0)], 2.0 * u, c);
                        self.line(&[p(21.0, 9.0), p(15.5, 15.0)], 2.0 * u, c);
                    }
                    _ => {
                        self.arc(ox, oy, 4.0 * u, -0.9, 0.9, 1.8 * u, c);
                        if name == "volume_up" { self.arc(ox, oy, 8.0 * u, -0.9, 0.9, 1.8 * u, c); }
                    }
                }
            }
            "brightness_down" | "brightness_up" | "kbd_illum_down" | "kbd_illum_up" => {
                let big = name.ends_with("_up");
                let kbd = name.starts_with("kbd");
                let (ox, oy) = p(12.0, if kbd { 9.0 } else { 12.0 });
                self.circle(ox, oy, if kbd { 3.0 } else { 4.0 } * u, c);
                let (r0, r1) = if big { (6.5, 10.0) } else { (6.5, 8.0) };
                for i in 0..8 {
                    let a = i as f32 * std::f32::consts::PI / 4.0;
                    if kbd && a.sin() > 0.3 { continue; }
                    self.line(&[(ox + r0 * u * a.cos(), oy + r0 * u * a.sin()), (ox + r1 * u * a.cos(), oy + r1 * u * a.sin())], 1.8 * u, c);
                }
                if kbd {
                    let a = p(4.0, 15.0);
                    self.rrect(a.0, a.1, 16.0 * u, 6.0 * u, 1.5 * u, c);
                }
            }
            "close" => {
                self.line(&[p(6.0, 6.0), p(18.0, 18.0)], 2.2 * u, c);
                self.line(&[p(18.0, 6.0), p(6.0, 18.0)], 2.2 * u, c);
            }
            _ => return false,
        }
        true
    }
}
