//! Little load graphs: cpu, mem, net, temp. Samples only while the bar is lit.
//! Options: show = ["cpu", "mem", "net", "temp"], interval = seconds.

use crate::config::Opts;
use crate::gfx::{Gfx, Rgb, H};
use crate::widget::{Cx, Rect, Widget};
use std::collections::VecDeque;
use std::fs;
use std::time::{Duration, Instant};

const HISTORY: usize = 40;

#[derive(Clone, Copy, PartialEq)]
enum Kind { Cpu, Mem, Net, Temp }

struct Graph {
    kind: Kind,
    values: VecDeque<f32>, // raw values: fraction, fraction, bytes/s (download), °C
    upload: VecDeque<f32>, // net only: bytes/s
    label: String,
}

pub struct Stats {
    graphs: Vec<Graph>,
    interval: Duration,
    last: Option<Instant>,
    cpu_prev: Option<(u64, u64)>,
    net_prev: Option<(u64, u64, Instant)>,
    temp_path: Option<String>,
}

impl Stats {
    pub fn new(o: &toml::Table) -> Self {
        let mut show = o.strs("show");
        if show.is_empty() { show = vec!["cpu".into(), "mem".into(), "net".into(), "temp".into()]; }
        let graphs = show.iter().filter_map(|s| match s.as_str() {
            "cpu" => Some(Kind::Cpu), "mem" => Some(Kind::Mem), "net" => Some(Kind::Net), "temp" => Some(Kind::Temp), _ => None,
        }).map(|kind| Graph { kind, values: VecDeque::new(), upload: VecDeque::new(), label: String::new() }).collect();
        let mut s = Stats {
            graphs,
            interval: Duration::from_secs_f32(o.num("interval").unwrap_or(2.0).max(0.5)),
            last: None, cpu_prev: None, net_prev: None,
            temp_path: find_cpu_temp(),
        };
        s.sample(Instant::now());
        s
    }

    fn sample(&mut self, now: Instant) {
        let cpu = self.cpu();
        let net = self.net(now);
        let mem = mem();
        let temp = self.temp_path.as_ref().and_then(|p| fs::read_to_string(p).ok())
            .and_then(|s| s.trim().parse::<f32>().ok()).map(|m| m / 1000.0);
        for g in &mut self.graphs {
            let (v, label) = match g.kind {
                Kind::Cpu => (cpu, cpu.map(|c| format!("CPU {:.0}%", c * 100.0))),
                Kind::Mem => (mem, mem.map(|m| format!("MEM {:.0}%", m * 100.0))),
                Kind::Net => {
                    if let Some((_, up)) = net {
                        g.upload.push_back(up);
                        if g.upload.len() > HISTORY { g.upload.pop_front(); }
                    }
                    // Drawn specially (with arrows) in draw(); label holds "down|up".
                    (net.map(|n| n.0), net.map(|(d, u)| format!("{}|{}", rate(d), rate(u))))
                }
                Kind::Temp => (temp, temp.map(|t| format!("{t:.0}°C"))),
            };
            if let (Some(v), Some(l)) = (v, label) {
                g.values.push_back(v);
                if g.values.len() > HISTORY { g.values.pop_front(); }
                g.label = l;
            }
        }
        self.last = Some(now);
    }

    fn cpu(&mut self) -> Option<f32> {
        let stat = fs::read_to_string("/proc/stat").ok()?;
        let nums: Vec<u64> = stat.lines().next()?.split_whitespace().skip(1).filter_map(|v| v.parse().ok()).collect();
        let idle = nums.get(3)? + nums.get(4).unwrap_or(&0);
        let total: u64 = nums.iter().take(8).sum();
        let prev = self.cpu_prev.replace((idle, total))?;
        let dt = total.saturating_sub(prev.1);
        (dt > 0).then(|| 1.0 - idle.saturating_sub(prev.0) as f32 / dt as f32)
    }

    /// (download, upload) in bytes/s.
    fn net(&mut self, now: Instant) -> Option<(f32, f32)> {
        let dev = fs::read_to_string("/proc/net/dev").ok()?;
        let (rx, tx) = dev.lines().skip(2).filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            if name.trim() == "lo" { return None; }
            let f: Vec<u64> = rest.split_whitespace().filter_map(|v| v.parse().ok()).collect();
            Some((*f.first()?, *f.get(8)?))
        }).fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        let (prx, ptx, pt) = self.net_prev.replace((rx, tx, now))?;
        let dt = (now - pt).as_secs_f32();
        (dt > 0.0).then(|| (rx.saturating_sub(prx) as f32 / dt, tx.saturating_sub(ptx) as f32 / dt))
    }
}

fn mem() -> Option<f32> {
    let info = fs::read_to_string("/proc/meminfo").ok()?;
    let get = |k: &str| info.lines().find(|l| l.starts_with(k))?.split_whitespace().nth(1)?.parse::<f32>().ok();
    Some(1.0 - get("MemAvailable:")? / get("MemTotal:")?)
}

fn find_cpu_temp() -> Option<String> {
    for e in fs::read_dir("/sys/class/hwmon").ok()?.flatten() {
        if fs::read_to_string(e.path().join("name")).ok()?.trim() == "coretemp" {
            return Some(e.path().join("temp1_input").to_string_lossy().into_owned());
        }
    }
    None
}

const DOWN: Rgb = Rgb(0.3, 0.65, 1.0);
const UP: Rgb = Rgb(1.0, 0.6, 0.25);

/// A small ▼ (down) or ▲ (up) centred on (cx, cy).
fn arrow(g: &mut Gfx, cx: f32, cy: f32, down: bool, c: Rgb) {
    let (t, b) = if down { (cy - 4.0, cy + 4.0) } else { (cy + 4.0, cy - 4.0) };
    g.poly(&[(cx - 4.5, t), (cx + 4.5, t), (cx, b)], c);
}

fn rate(b: f32) -> String {
    match b {
        b if b >= 1e6 => format!("{:.1}M", b / 1e6),
        b if b >= 1e3 => format!("{:.0}K", b / 1e3),
        b => format!("{b:.0}B"),
    }
}

impl Widget for Stats {
    fn deadline(&self) -> Option<Instant> {
        Some(self.last.map_or_else(Instant::now, |l| l + self.interval))
    }

    fn tick(&mut self, cx: &mut Cx) -> bool {
        if self.last.is_some_and(|l| cx.now < l + self.interval) { return false; }
        self.sample(cx.now);
        true
    }

    fn draw(&mut self, g: &mut Gfx, r: Rect, _: Instant) {
        let n = self.graphs.len();
        if n == 0 { return; }
        let gap = 8.0;
        let w = (r.w - gap * (n as f32 - 1.0)) / n as f32;
        for (i, gr) in self.graphs.iter().enumerate() {
            let x = r.x + i as f32 * (w + gap);
            let (color, data): (Rgb, Vec<f32>) = match gr.kind {
                Kind::Cpu => (Rgb(0.35, 0.85, 0.45), gr.values.iter().copied().collect()),
                Kind::Mem => (Rgb(0.7, 0.5, 1.0), gr.values.iter().copied().collect()),
                Kind::Net => {
                    // Download (blue, filled) and upload (orange line) share one scale.
                    let max = gr.values.iter().chain(&gr.upload).copied().fold(100e3, f32::max);
                    let up: Vec<f32> = gr.upload.iter().map(|v| v / max).collect();
                    let down: Vec<f32> = gr.values.iter().map(|v| v / max).collect();
                    g.rrect(x, 2.0, w, H - 4.0, 7.0, Rgb::grey(0.08));
                    g.sparkline(&down, x + 3.0, 24.0, w - 6.0, H - 29.0, DOWN);
                    g.trace(&up, x + 3.0, 24.0, w - 6.0, H - 29.0, UP);
                    let (d, u) = gr.label.split_once('|').unwrap_or(("", ""));
                    let half = (w - 10.0) / 2.0;
                    arrow(g, x + 10.0, 14.0, true, DOWN);
                    g.text(d, x + 17.0, 19.0, 13.0, true, Rgb::grey(0.9), half - 12.0);
                    arrow(g, x + 10.0 + half, 14.0, false, UP);
                    g.text(u, x + 17.0 + half, 19.0, 13.0, true, Rgb::grey(0.9), half - 12.0);
                    continue;
                }
                Kind::Temp => (Rgb(1.0, 0.55, 0.2), gr.values.iter().map(|t| (t - 30.0) / 70.0).collect()),
            };
            g.rrect(x, 2.0, w, H - 4.0, 7.0, Rgb::grey(0.08));
            g.sparkline(&data, x + 3.0, 24.0, w - 6.0, H - 29.0, color);
            g.text(&gr.label, x + 6.0, 19.0, 13.0, true, Rgb::grey(0.9), w - 10.0);
        }
    }
}
