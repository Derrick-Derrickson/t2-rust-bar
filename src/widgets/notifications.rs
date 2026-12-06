//! Notification overlay: an over-the-top entrance (cycling through the effects in fx.rs),
//! a streak banner when several arrive close together, then the card with a timeout bar.
//! Tap it to open (default action), tap × to dismiss. "+N" shows how many more are waiting.
//!
//! Options: effects = ["flames", "lasers", "lightning", "slam", "shockwave", "glitch"]
//!          (played in turn; [] for none), streaks = true, streak_window = 8 (seconds)

use crate::config::Opts;
use crate::fx::{self, Kind, Pose};
use crate::gfx::{Gfx, Rgb, H};
use crate::sources::{Event, Notification};
use crate::widget::{Cmd, Cx, Phase, Rect, Touch, Widget};
use std::time::{Duration, Instant};
use tiny_skia::{IntRect, Transform};

const CLOSE_W: f32 = 52.0;
/// The timeout bar only needs to move smoothly, not at full frame rate.
const BAR_FRAME: Duration = Duration::from_millis(33);
/// How long the widgets beneath take to fade out as a card arrives.
const FADE_IN: f32 = 0.25;

#[derive(Clone)]
struct Shown {
    n: Notification,
    start: Instant,
    intro: Option<Kind>,
    seed: u32,
    version: u32,
}

impl Shown {
    fn intro_secs(&self) -> f32 { self.intro.map_or(0.0, Kind::duration) }
    fn settled_at(&self) -> Instant { self.start + Duration::from_secs_f32(self.intro_secs()) }
    /// The timeout only starts once the entrance has finished.
    fn until(&self) -> Option<Instant> { self.n.timeout.map(|t| self.settled_at() + t) }
}

pub struct Notifications {
    queue: Vec<Shown>, // newest last
    leaving: Vec<(Shown, Instant)>,
    pressed: Option<bool>, // Some(true) = close button
    effects: Vec<Kind>,
    next_fx: usize,
    streaks: bool,
    streak_window: Duration,
    streak: (u32, Option<Instant>),
    banner: Option<(u32, Instant, u32)>, // (streak count, start, seed)
    seed: u32,
    rect: Rect,
    /// The settled card, cached so only the timeout bar is drawn each frame.
    cache: Option<((u32, u32, Option<bool>, usize, u32), tiny_skia::Pixmap)>,
    last_draw: Instant,
}

impl Notifications {
    pub fn new(o: &toml::Table) -> Self {
        let effects = if o.get("effects").is_some() {
            o.strs("effects").iter().filter_map(|s| Kind::from_name(s)).collect()
        } else {
            Kind::ALL.to_vec()
        };
        Notifications {
            queue: vec![], leaving: vec![], pressed: None, effects, next_fx: 0,
            streaks: o.get("streaks").and_then(|v| v.as_bool()).unwrap_or(true),
            streak_window: Duration::from_secs_f32(o.num("streak_window").unwrap_or(8.0)),
            streak: (0, None), banner: None, seed: 0x1234_5678, rect: Rect::default(),
            cache: None, last_draw: Instant::now(),
        }
    }

    fn new_seed(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        self.seed
    }

    fn intro_running(&self, now: Instant) -> bool {
        self.queue.last().is_some_and(|s| now < s.settled_at())
    }

    fn banner_running(&self, now: Instant) -> bool {
        self.banner.is_some_and(|(_, st, _)| (now - st).as_secs_f32() < fx::BANNER_SECS)
    }

    fn leave(&mut self, s: Shown, now: Instant) {
        self.leaving.push((s, now));
    }
}

/// The card itself, drawn at rect `r`.
fn draw_card(g: &mut Gfx, top: &Shown, more: usize, pressed: Option<bool>, r: Rect, now: Instant) {
    let n = &top.n;
    let bg = if pressed == Some(false) { Rgb::grey(0.26) } else { Rgb::grey(0.14) };
    g.rrect(r.x, 1.0, r.w, H - 2.0, 10.0, bg);

    let mut x = r.x + 10.0;
    if let Some(icon) = &n.icon {
        g.image(icon, x, 8.0, 44.0, 44.0);
        x += 52.0;
    }
    let close_x = r.right() - CLOSE_W;
    let badge_w = if more > 0 { 40.0 } else { 0.0 };
    let tw = close_x - x - badge_w - 6.0;

    let (line1, line2) = if n.body.is_empty() { (n.app_name.as_str(), n.summary.as_str()) } else { (n.summary.as_str(), n.body.as_str()) };
    let line1 = if line1.is_empty() { n.app_name.as_str() } else { line1 };
    g.text(line1, x, 25.0, 17.0, true, Rgb::WHITE, tw);
    g.text(line2, x, 46.0, 14.0, false, Rgb::grey(0.75), tw);

    if more > 0 {
        let bx = close_x - badge_w;
        g.rrect(bx, 18.0, 34.0, 24.0, 12.0, Rgb::grey(0.3));
        g.text_centered(&format!("+{more}"), bx + 17.0, 30.0, 13.0, true, Rgb::WHITE, 32.0);
    }
    if pressed == Some(true) {
        g.rrect(close_x + 4.0, 6.0, CLOSE_W - 10.0, H - 12.0, 9.0, Rgb::grey(0.4));
    }
    g.icon("close", close_x + CLOSE_W / 2.0 - 3.0, H / 2.0, 22.0, Rgb::grey(0.85));
    draw_timeout(g, top, r, now);
}

fn draw_timeout(g: &mut Gfx, top: &Shown, r: Rect, now: Instant) {
    if let (Some(t), Some(until)) = (top.n.timeout, top.until()) {
        let left = if now < top.settled_at() { 1.0 } else {
            until.saturating_duration_since(now).as_secs_f32() / t.as_secs_f32().max(0.001)
        };
        g.rect(r.x + 10.0, H - 5.0, (r.w - 20.0) * left.clamp(0.0, 1.0), 2.5, Rgb(0.35, 0.75, 1.0));
    }
}

/// Draw a card through a pose: shifted, scaled, faded or sliced into glitching bands.
fn draw_posed(g: &mut Gfx, card: &tiny_skia::Pixmap, r: Rect, p: &Pose, seed: u32, t: f32) {
    if p.alpha <= 0.0 || p.scale_y <= 0.001 || p.scale <= 0.001 { return; }
    let (sx, sy) = (p.scale, p.scale * p.scale_y);
    let tx = r.x + p.dx + r.w / 2.0 - sx * r.w / 2.0;
    let ty = H / 2.0 - sy * H / 2.0;
    g.alpha = p.alpha;
    if p.glitch <= 0.5 {
        g.pixmap(card, Transform::from_row(sx, 0.0, 0.0, sy, tx, ty));
    } else {
        let bands = 6;
        let bh = (H as u32) / bands;
        let s = seed ^ ((t / 0.05) as u32).wrapping_mul(40503);
        for b in 0..bands {
            if let Some(band) = card.clone_rect(IntRect::from_xywh(0, (b * bh) as i32, card.width(), bh).unwrap()) {
                let off = (fx::rnd(s, b) - 0.5) * 2.0 * p.glitch;
                g.pixmap(&band, Transform::from_translate(tx + off, ty + (b * bh) as f32));
            }
        }
    }
    g.alpha = 1.0;
}

impl Widget for Notifications {
    fn event(&mut self, ev: &Event, cx: &mut Cx) -> bool {
        match ev {
            Event::NotifyShow(n) => {
                if let Some(s) = self.queue.iter_mut().find(|s| s.n.id == n.id) {
                    // An update to a notification already showing: no fanfare again.
                    s.n = n.clone();
                    s.start = cx.now - Duration::from_secs_f32(s.intro_secs());
                    s.version += 1;
                } else {
                    let intro = (!self.effects.is_empty()).then(|| {
                        let k = self.effects[self.next_fx % self.effects.len()];
                        self.next_fx += 1;
                        k
                    });
                    let seed = self.new_seed();
                    self.queue.push(Shown { n: n.clone(), start: cx.now, intro, seed, version: 0 });
                    // Streaks: several notifications close together earn a banner.
                    let within = self.streak.1.is_some_and(|t| cx.now - t < self.streak_window);
                    self.streak = (if within { self.streak.0 + 1 } else { 1 }, Some(cx.now));
                    if self.streaks && self.streak.0 >= 2 {
                        let seed = self.new_seed();
                        self.banner = Some((self.streak.0, cx.now, seed));
                    }
                }
                cx.cmds.push(Cmd::Wake);
            }
            Event::NotifyClose(id) => {
                if let Some(i) = self.queue.iter().position(|s| s.n.id == *id) {
                    let s = self.queue.remove(i);
                    self.leave(s, cx.now);
                    cx.cmds.push(Cmd::NotifyClosed { id: *id, reason: 3 });
                }
            }
            _ => return false,
        }
        true
    }

    fn active(&self) -> bool {
        !self.queue.is_empty() || !self.leaving.is_empty()
    }

    fn spill(&self, now: Instant) -> bool {
        self.intro_running(now) || self.banner_running(now)
            || self.leaving.iter().any(|(_, t)| (now - *t).as_secs_f32() < fx::OUTRO_SECS)
    }

    fn cover(&self, now: Instant) -> f32 {
        if let Some(top) = self.queue.last() {
            return if top.intro.is_some() { fx::ease_in_out((now - top.start).as_secs_f32() / FADE_IN) } else { 1.0 };
        }
        // The last card is leaving: let the widgets beneath fade back in as it collapses.
        self.leaving.iter().map(|(_, t)| 1.0 - fx::ease_in_out((now - *t).as_secs_f32() / fx::OUTRO_SECS))
            .fold(0.0, f32::max)
    }

    fn animating(&self) -> bool {
        // Called right after a draw, so "now" is close enough.
        let now = Instant::now();
        self.spill(now) || !self.leaving.is_empty()
    }

    fn deadline(&self) -> Option<Instant> {
        let frame = self.queue.last().filter(|s| s.n.timeout.is_some()).map(|_| self.last_draw + BAR_FRAME);
        self.queue.iter().filter_map(Shown::until).chain(frame).min()
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        let mut changed = self.queue.last().is_some_and(|s| s.n.timeout.is_some()) && cx.now >= self.last_draw + BAR_FRAME;
        let mut expired = vec![];
        self.queue.retain(|s| {
            let keep = s.until().is_none_or(|u| u > cx.now);
            if !keep {
                cx.cmds.push(Cmd::NotifyClosed { id: s.n.id, reason: 1 });
                changed = true;
                expired.push(s.clone());
            }
            keep
        });
        for s in expired { self.leave(s, cx.now); }
        changed
    }

    fn touch(&mut self, t: Touch, w: f32, cx: &mut Cx) -> bool {
        let on_close = t.x >= w - CLOSE_W;
        match t.phase {
            Phase::Down => self.pressed = Some(on_close),
            Phase::Move => if self.pressed != Some(on_close) { self.pressed = None },
            Phase::Cancel => self.pressed = None,
            Phase::Up => {
                if let (Some(close), Some(top)) = (self.pressed.take(), self.queue.pop()) {
                    let id = top.n.id;
                    if !close && top.n.actions.iter().any(|a| a.0 == "default") {
                        cx.cmds.push(Cmd::NotifyInvoke { id, action: "default".into() });
                    }
                    cx.cmds.push(Cmd::NotifyClosed { id, reason: 2 });
                    self.banner = None;
                    self.leave(top, cx.now);
                }
            }
        }
        true
    }

    fn draw(&mut self, g: &mut Gfx, r: Rect, now: Instant) {
        self.rect = r;
        self.last_draw = now;
        let len = g.width();
        self.leaving.retain(|(_, t)| (now - *t).as_secs_f32() < fx::OUTRO_SECS);

        if let Some(top) = self.queue.last().cloned() {
            let more = self.queue.len() - 1;
            let t = (now - top.start).as_secs_f32();
            // The card is rendered once (without its timeout bar) and reused every frame.
            let key = (top.n.id, top.version, self.pressed, more, r.w as u32);
            if self.cache.as_ref().is_none_or(|c| c.0 != key) {
                let pressed = self.pressed;
                let mut plain = top.clone();
                plain.n.timeout = None;
                let pix = g.offscreen(r.w.ceil() as u32, |g| draw_card(g, &plain, more, pressed, Rect { x: 0.0, w: r.w }, now));
                self.cache = Some((key, pix));
            }
            let card = &self.cache.as_ref().unwrap().1;
            match top.intro.filter(|_| now < top.settled_at()) {
                Some(kind) => {
                    fx::back(g, kind, top.seed, t, r, len);
                    draw_posed(g, card, r, &fx::pose(kind, top.seed, t, r, len), top.seed, t);
                    fx::front(g, kind, top.seed, t, r, len);
                }
                None => {
                    g.pixmap(card, Transform::from_translate(r.x.round(), 0.0));
                    draw_timeout(g, &top, r, now);
                }
            }
        }
        for (s, t0) in &self.leaving {
            let t = (now - *t0).as_secs_f32();
            let card = g.offscreen(r.w.ceil() as u32, |g| draw_card(g, s, 0, None, Rect { x: 0.0, w: r.w }, now));
            draw_posed(g, &card, r, &fx::outro_pose(t), s.seed, t);
            fx::outro_front(g, t, r);
        }
        if let Some((n, st, seed)) = self.banner {
            let t = (now - st).as_secs_f32();
            if t < fx::BANNER_SECS {
                fx::banner(g, seed, t, fx::streak_text(n), len);
            } else {
                self.banner = None;
            }
        }
    }
}
