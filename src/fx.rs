//! Over-the-top effects: notification entrances, streak banners and helpers for animation.
//!
//! An effect is a pure function of time since it started (plus a random seed), so it costs
//! nothing when not running and never accumulates state.

use crate::gfx::{Gfx, Rgb, H};
use crate::widget::Rect;
use std::f32::consts::PI;
use tiny_skia::BlendMode;

// ---------------------------------------------------------------- helpers

/// Deterministic pseudo-random number in [0, 1) from a seed and an index.
pub fn rnd(seed: u32, i: u32) -> f32 {
    let mut x = seed.wrapping_mul(0x9E37_79B9) ^ i.wrapping_mul(0x85EB_CA6B);
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x >> 8) as f32 / (1u32 << 24) as f32
}

pub fn clamp01(v: f32) -> f32 { v.clamp(0.0, 1.0) }
pub fn lerp(a: f32, b: f32, t: f32) -> f32 { a + (b - a) * t }
pub fn ease_out_cubic(t: f32) -> f32 { 1.0 - (1.0 - clamp01(t)).powi(3) }
pub fn ease_in_out(t: f32) -> f32 { let t = clamp01(t); t * t * (3.0 - 2.0 * t) }
pub fn ease_out_back(t: f32) -> f32 {
    let t = clamp01(t);
    let c = 1.9;
    1.0 + (c + 1.0) * (t - 1.0).powi(3) + c * (t - 1.0).powi(2)
}

/// Fire colour for a particle of age 0 (fresh, white-hot) .. 1 (dying, deep red).
pub fn fire(age: f32) -> Rgb {
    let a = clamp01(age);
    if a < 0.2 { Rgb(1.0, 0.95, 0.65).mix(Rgb(1.0, 0.75, 0.2), a / 0.2) }
    else if a < 0.55 { Rgb(1.0, 0.75, 0.2).mix(Rgb(1.0, 0.35, 0.02), (a - 0.2) / 0.35) }
    else { Rgb(1.0, 0.35, 0.02).mix(Rgb(0.45, 0.04, 0.02), (a - 0.55) / 0.45) }
}

/// Rising fire particles over [x0, x1], strongest while `env` is high.
pub fn flames(g: &mut Gfx, seed: u32, t: f32, x0: f32, x1: f32, n: u32, spawn_for: f32) {
    g.blend = BlendMode::Plus;
    for i in 0..n {
        let birth = rnd(seed, i * 7) * spawn_for;
        let life = 0.4 + rnd(seed, i * 7 + 1) * 0.45;
        let age = (t - birth) / life;
        if !(0.0..1.0).contains(&age) { continue; }
        let x = lerp(x0, x1, rnd(seed, i * 7 + 2)) + (age * 7.0 + i as f32).sin() * 6.0;
        let y = 66.0 - age * (60.0 + rnd(seed, i * 7 + 3) * 30.0);
        let r = (1.0 - age) * (9.0 + rnd(seed, i * 7 + 4) * 10.0) + 2.0;
        g.alpha = (1.0 - age) * 0.9;
        g.glow(x, y, r * 1.8, fire(age));
    }
    g.alpha = 1.0;
    g.blend = BlendMode::SourceOver;
}

/// Sparks flying out from (cx, cy) with gravity, drawn as short glowing streaks.
pub fn sparks(g: &mut Gfx, seed: u32, t: f32, cx: f32, cy: f32, n: u32, speed: f32, life: f32, c: Rgb) {
    if t < 0.0 || t > life { return; }
    g.blend = BlendMode::Screen;
    for i in 0..n {
        let a = rnd(seed, i * 3) * 2.0 * PI;
        let v = speed * (0.4 + rnd(seed, i * 3 + 1) * 0.6);
        let (vx, vy) = (a.cos() * v, a.sin() * v * 0.45);
        let pos = |tt: f32| (cx + vx * tt, cy + vy * tt + 160.0 * tt * tt);
        let (x, y) = pos(t);
        let (px, py) = pos((t - 0.035).max(0.0));
        g.alpha = (1.0 - t / life).powf(1.5);
        g.line(&[(px, py), (x, y)], 2.0, c.mix(Rgb::WHITE, 0.5));
    }
    g.alpha = 1.0;
    g.blend = BlendMode::SourceOver;
}

// ---------------------------------------------------------------- notification entrances

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind { Flames, Lasers, Lightning, Slam, Shockwave, Glitch }

impl Kind {
    pub const ALL: [Kind; 6] = [Kind::Flames, Kind::Lasers, Kind::Lightning, Kind::Slam, Kind::Shockwave, Kind::Glitch];

    pub fn from_name(s: &str) -> Option<Kind> {
        Some(match s {
            "flames" => Kind::Flames, "lasers" => Kind::Lasers, "lightning" => Kind::Lightning,
            "slam" => Kind::Slam, "shockwave" => Kind::Shockwave, "glitch" => Kind::Glitch,
            _ => return None,
        })
    }

    /// Seconds until the card has fully settled.
    pub fn duration(self) -> f32 {
        match self {
            Kind::Flames => 1.5, Kind::Lasers => 1.3, Kind::Lightning => 1.3,
            Kind::Slam => 1.2, Kind::Shockwave => 1.4, Kind::Glitch => 1.0,
        }
    }
}

/// How the notification card is placed during an entrance.
pub struct Pose {
    pub dx: f32,
    pub scale: f32,
    pub scale_y: f32,
    pub alpha: f32,
    /// 0 = clean; >0 = slice the card into jittering bands this far (px).
    pub glitch: f32,
}

impl Pose {
    fn settled() -> Pose { Pose { dx: 0.0, scale: 1.0, scale_y: 1.0, alpha: 1.0, glitch: 0.0 } }
}

pub fn pose(kind: Kind, seed: u32, t: f32, r: Rect, len: f32) -> Pose {
    let mut p = Pose::settled();
    match kind {
        Kind::Flames => {
            p.alpha = ease_in_out((t - 0.2) / 0.4);
            p.scale_y = ease_out_back((t - 0.15) / 0.45);
        }
        Kind::Lasers => {
            p.scale_y = ease_out_back((t - 0.4) / 0.35);
            p.alpha = if t < 0.4 { 0.0 } else { 1.0 };
        }
        Kind::Lightning => {
            let flick = rnd(seed ^ 0xA5A5, (t / 0.05) as u32);
            p.alpha = if t < 0.3 { 0.0 } else if t < 0.75 { if flick > 0.4 { 1.0 } else { 0.25 } } else { 1.0 };
        }
        Kind::Slam => {
            p.dx = (len - r.x) * (1.0 - ease_out_back(t / 0.32));
            if t > 0.32 {
                p.dx += (t * 95.0).sin() * 9.0 * (-(t - 0.32) * 7.0).exp();
            }
        }
        Kind::Shockwave => {
            let e = ease_out_back((t - 0.12) / 0.45);
            p.scale = lerp(0.4, 1.0, e);
            p.alpha = clamp01((t - 0.12) / 0.2);
        }
        Kind::Glitch => {
            let k = 1.0 - clamp01((t - 0.55) / 0.35);
            p.glitch = 70.0 * k;
            p.dx = (rnd(seed, (t / 0.045) as u32) - 0.5) * 30.0 * k;
            p.alpha = if k > 0.0 && rnd(seed ^ 77, (t / 0.06) as u32) < 0.15 { 0.3 } else { 1.0 };
        }
    }
    p
}

/// Effects drawn behind the card. `r` is the card's rect, `len` the bar length.
pub fn back(g: &mut Gfx, kind: Kind, seed: u32, t: f32, r: Rect, len: f32) {
    match kind {
        Kind::Flames => {
            // A wall of fire across the whole bar, densest around the card.
            flames(g, seed, t, 0.0, len, 150, 0.9);
            flames(g, seed ^ 0x51, t, r.x - 60.0, r.right() + 60.0, 90, 1.0);
        }
        Kind::Slam => {
            // Speed lines streaking left.
            let k = 1.0 - clamp01(t / 0.9);
            if k <= 0.0 { return; }
            g.blend = BlendMode::Screen;
            for i in 0..70 {
                let y = 3.0 + rnd(seed, i * 5) * (H - 6.0);
                let l = 80.0 + rnd(seed, i * 5 + 1) * 320.0;
                let x = len - ((t * 3200.0 + rnd(seed, i * 5 + 2) * (len + 400.0)) % (len + 400.0));
                g.alpha = 0.55 * k;
                let c = if i % 3 == 0 { Rgb(1.0, 0.9, 0.4) } else { Rgb::WHITE };
                g.line(&[(x, y), (x + l, y)], 1.0 + rnd(seed, i * 5 + 3) * 2.0, c);
            }
            g.reset_style();
        }
        _ => {}
    }
}

/// Effects drawn over the card.
pub fn front(g: &mut Gfx, kind: Kind, seed: u32, t: f32, r: Rect, len: f32) {
    let (cx, cy) = (r.x + r.w / 2.0, H / 2.0);
    match kind {
        Kind::Flames => {
            if t < 1.4 { flames(g, seed ^ 0x99, t, r.x, r.right(), 40, 1.1); }
        }
        Kind::Lasers => {
            let red = Rgb(1.0, 0.15, 0.25);
            let cyan = Rgb(0.1, 0.9, 1.0);
            let shoot = ease_out_cubic(t / 0.3);
            let fade = 1.0 - clamp01((t - 0.45) / 0.45);
            if fade > 0.0 {
                let wob = 1.0 + (t * 70.0).sin() * 0.25;
                g.alpha = fade;
                g.beam(&[(0.0, cy), (lerp(0.0, cx, shoot), cy)], 4.0 * wob, red);
                g.beam(&[(len, cy), (lerp(len, cx, shoot), cy)], 4.0 * wob, cyan);
                g.alpha = 1.0;
            }
            if t > 0.28 {
                let f = 1.0 - clamp01((t - 0.28) / 0.45);
                g.blend = BlendMode::Screen;
                g.alpha = f;
                g.glow(cx, cy, 30.0 + 140.0 * (1.0 - f), Rgb::WHITE);
                g.glow(cx, cy, 60.0 + 200.0 * (1.0 - f), Rgb(0.8, 0.4, 1.0));
                g.reset_style();
            }
            sparks(g, seed, t - 0.3, cx, cy, 60, 900.0, 0.7, Rgb(1.0, 0.8, 0.3));
        }
        Kind::Lightning => {
            if t > 0.8 { return; }
            let bucket = (t / 0.06) as u32;
            let s = seed ^ bucket.wrapping_mul(7919);
            if rnd(s, 999) < 0.35 {
                g.blend = BlendMode::Screen;
                g.alpha = 0.45 * (1.0 - t / 0.8);
                g.rect(0.0, 0.0, len, H, Rgb(0.3, 0.2, 0.6));
                g.reset_style();
            }
            g.alpha = 1.0 - clamp01((t - 0.55) / 0.25);
            for b in 0..4 {
                let xa = rnd(s, b * 11) * len;
                let xb = if b == 0 { cx } else { rnd(s, b * 11 + 1) * len };
                let (xa, xb) = (xa.min(xb), xa.max(xb).max(xa.min(xb) + 120.0));
                let steps = ((xb - xa) / 28.0).ceil().max(3.0) as u32;
                let pts: Vec<(f32, f32)> = (0..=steps).map(|k| {
                    let x = lerp(xa, xb, k as f32 / steps as f32);
                    let y = if k == 0 || k == steps { cy } else { 6.0 + rnd(s, b * 100 + k) * (H - 12.0) };
                    (x, y)
                }).collect();
                g.beam(&pts, 2.2, Rgb(0.55, 0.6, 1.0));
                // A forked branch from a random joint.
                let j = (rnd(s, b * 7 + 3) * steps as f32) as usize;
                let (bx, by) = pts[j.min(pts.len() - 1)];
                let dir = if rnd(s, b * 7 + 4) < 0.5 { -1.0 } else { 1.0 };
                let branch: Vec<(f32, f32)> = (0..4).map(|k| (bx + dir * k as f32 * 22.0, by + (rnd(s, b * 50 + k) - 0.5) * 40.0)).collect();
                g.beam(&branch, 1.4, Rgb(0.7, 0.6, 1.0));
            }
            g.alpha = 1.0;
        }
        Kind::Slam => {
            if t < 0.32 { return; }
            let tt = t - 0.32;
            let (ix, iy) = (r.x + 6.0, cy);
            // Manga impact burst.
            let grow = ease_out_cubic(tt / 0.12);
            let k = 1.0 - clamp01((tt - 0.1) / 0.5);
            if k > 0.0 {
                g.blend = BlendMode::Screen;
                g.alpha = 0.85 * k;
                for i in 0..22 {
                    let a = i as f32 / 22.0 * 2.0 * PI + rnd(seed, i) * 0.2;
                    let l = (120.0 + rnd(seed, i + 50) * 260.0) * grow;
                    let w = 0.05;
                    g.poly(&[(ix, iy), (ix + (a - w).cos() * l, iy + (a - w).sin() * l * 0.5),
                             (ix + (a + w).cos() * l, iy + (a + w).sin() * l * 0.5)],
                           if i % 2 == 0 { Rgb::WHITE } else { Rgb(1.0, 0.85, 0.2) });
                }
                g.glow(ix, iy, 70.0 * grow, Rgb::WHITE);
                g.reset_style();
                g.alpha = k;
                g.text_fx("!!", r.x - 70.0, 48.0, 46.0, true, 0.3, &|v| Rgb(1.0, 0.95, 0.3).mix(Rgb(1.0, 0.4, 0.05), v), 80.0);
                g.alpha = 1.0;
            }
        }
        Kind::Shockwave => {
            g.blend = BlendMode::Screen;
            for k in 0..5 {
                let tt = t - k as f32 * 0.07;
                if tt <= 0.0 { continue; }
                let rad = ease_out_cubic(tt / 1.1) * (len * 0.75);
                let a = 1.0 - clamp01(rad / (len * 0.75));
                if a <= 0.0 { continue; }
                g.alpha = a;
                let c = Rgb::hsv(k as f32 * 0.18 + t * 0.5, 0.85, 1.0);
                for side in [-1.0, 1.0] {
                    let x = cx + side * rad;
                    let bulge = 14.0 * a;
                    g.beam(&[(x - side * bulge, 0.0), (x, cy), (x - side * bulge, H)], 2.5, c);
                }
            }
            let f = 1.0 - clamp01(t / 0.35);
            g.alpha = f;
            g.glow(cx, cy, 40.0 + 100.0 * (1.0 - f), Rgb::WHITE);
            g.reset_style();
            sparks(g, seed, t, cx, cy, 50, 1100.0, 0.9, Rgb(0.6, 0.9, 1.0));
        }
        Kind::Glitch => {
            let k = 1.0 - clamp01((t - 0.55) / 0.35);
            if k <= 0.0 { return; }
            let s = seed ^ ((t / 0.05) as u32).wrapping_mul(2654435761);
            g.blend = BlendMode::Screen;
            for i in 0..26 {
                let x = rnd(s, i * 4) * len;
                let y = (rnd(s, i * 4 + 1) * 8.0).floor() * 7.5;
                let w = 10.0 + rnd(s, i * 4 + 2) * 160.0;
                let c = [Rgb(1.0, 0.1, 0.8), Rgb(0.1, 1.0, 1.0), Rgb::WHITE, Rgb(0.2, 1.0, 0.3)][(rnd(s, i * 4 + 3) * 4.0) as usize % 4];
                g.alpha = 0.6 * k;
                g.rect(x, y, w, 7.5, c);
            }
            g.reset_style();
        }
    }
}

// ---------------------------------------------------------------- streak banner

pub const BANNER_SECS: f32 = 1.7;

pub fn streak_text(n: u32) -> &'static str {
    match n {
        0 | 1 => "",
        2 => "DOUBLE PING!",
        3 => "TRIPLE PING!",
        4 => "PING STORM!",
        5 => "NOTIFICATION FRENZY!",
        _ => "INBOX APOCALYPSE!",
    }
}

/// Huge punch-in banner across the whole bar, over everything.
pub fn banner(g: &mut Gfx, seed: u32, t: f32, text: &str, len: f32) {
    if !(0.0..BANNER_SECS).contains(&t) { return; }
    let out = clamp01((t - 1.3) / 0.4);
    // Darken the bar so the banner pops.
    g.alpha = 0.7 * (1.0 - out) * clamp01(t / 0.08);
    g.rect(0.0, 0.0, len, H, Rgb::BLACK);
    g.alpha = 1.0;
    flames(g, seed, t, len * 0.2, len * 0.8, 120, 1.2);

    let punch = if t < 0.22 { lerp(2.4, 1.0, ease_out_back(t / 0.22)) } else { 1.0 + (t * 30.0).sin() * 0.015 };
    let size = 42.0 * punch;
    let w = g.text_width(text, size, true);
    let x = len / 2.0 - w / 2.0 - out * len * 0.7;
    let y = 30.0 + size * 0.36;
    g.alpha = 1.0 - out;
    // Thick dark outline, then a molten-gold gradient fill, slanted.
    for (dx, dy) in [(-3.0, 0.0), (3.0, 0.0), (0.0, -3.0), (0.0, 3.0), (-2.0, -2.0), (2.0, 2.0), (-2.0, 2.0), (2.0, -2.0)] {
        g.text_fx(text, x + dx, y + dy, size, true, 0.28, &|_| Rgb(0.25, 0.02, 0.0), len);
    }
    g.text_fx(text, x, y, size, true, 0.28, &|v| Rgb(1.0, 1.0, 0.75).mix(Rgb(1.0, 0.72, 0.1), v).mix(Rgb(1.0, 0.3, 0.0), (v - 0.6).max(0.0) * 2.0), len);
    // A shine sweeping across.
    let sweep = x + ((t * 1.4) % 1.0) * (w + 200.0) - 100.0;
    g.blend = BlendMode::Screen;
    g.alpha = 0.6 * (1.0 - out);
    g.poly(&[(sweep, 0.0), (sweep + 30.0, 0.0), (sweep + 10.0, H), (sweep - 20.0, H)], Rgb::WHITE);
    g.reset_style();
}

// ---------------------------------------------------------------- exit

pub const OUTRO_SECS: f32 = 0.5;

/// Pose of a card leaving: collapses to a line, which then shrinks into a point.
pub fn outro_pose(t: f32) -> Pose {
    let k = clamp01(t / (OUTRO_SECS * 0.6));
    Pose { dx: 0.0, scale: 1.0, scale_y: 1.0 - ease_in_out(k), alpha: 1.0, glitch: 0.0 }
}

pub fn outro_front(g: &mut Gfx, t: f32, r: Rect) {
    let k = clamp01((t - OUTRO_SECS * 0.4) / (OUTRO_SECS * 0.6));
    let w = r.w * (1.0 - ease_in_out(k)) / 2.0;
    let cx = r.x + r.w / 2.0;
    g.alpha = 1.0 - k * 0.5;
    g.beam(&[(cx - w, H / 2.0), (cx + w, H / 2.0)], 1.5, Rgb(0.6, 0.85, 1.0));
    g.alpha = 1.0;
}
