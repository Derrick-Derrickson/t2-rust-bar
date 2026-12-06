//! Screenshots and recordings of exactly what the bar shows.
//!
//! Only one program can drive the display, so `rust-bar screenshot` / `rust-bar record` ask the
//! running bar: they write a request to $XDG_RUNTIME_DIR/rust-bar/capture.json, and the bar
//! saves frames as it presents them, then writes a `done` file.

use crate::sources::watch::runtime_dir;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tiny_skia::Pixmap;

const HELP: &str = "\
rust-bar screenshot [FILE.png]          save what the bar shows (default: rust-bar.png)
rust-bar record SECONDS [FILE.gif|DIR]  record the bar; a .gif needs ffmpeg (default: rust-bar.gif)
                                        a DIR gets one PNG per frame, named by milliseconds

The bar wakes up for the capture. Recordings only save frames that changed.";

#[derive(Serialize, Deserialize)]
pub struct Request {
    /// Directory to write frames into, plus `done` when finished.
    pub dir: PathBuf,
    /// 0 for a single frame.
    pub seconds: f32,
}

/// Bar side: an active capture.
pub struct Recorder {
    dir: PathBuf,
    start: Instant,
    until: Instant,
    single: bool,
}

impl Recorder {
    pub fn new(r: Request, now: Instant) -> Self {
        let seconds = r.seconds.clamp(0.0, 120.0);
        Recorder { dir: r.dir, start: now, until: now + Duration::from_secs_f32(seconds), single: seconds == 0.0 }
    }

    pub fn deadline(&self) -> Option<Instant> {
        (!self.single).then_some(self.until)
    }

    /// Call after each render. Returns false once the capture is finished.
    pub fn frame(&mut self, pix: &Pixmap, presented: bool, now: Instant) -> bool {
        if presented {
            let ms = (now - self.start).as_millis();
            if let Err(e) = save_png(pix, &self.dir.join(format!("{ms:07}.png"))) {
                eprintln!("rust-bar: capture: {e}");
                return self.finish();
            }
            if self.single { return self.finish(); }
        }
        if now >= self.until { return self.finish(); }
        true
    }

    fn finish(&self) -> bool {
        let _ = fs::write(self.dir.join("done"), b"");
        false
    }
}

fn save_png(pix: &Pixmap, path: &Path) -> Result<(), String> {
    let mut img = image::RgbaImage::new(pix.width(), pix.height());
    for (dst, src) in img.pixels_mut().zip(pix.pixels()) {
        let c = src.demultiply();
        *dst = image::Rgba([c.red(), c.green(), c.blue(), 255]);
    }
    img.save(path).map_err(|e| e.to_string())
}

/// Read and remove a pending request (called when the watcher sees capture.json).
pub fn take_request() -> Option<Request> {
    let path = runtime_dir().join("capture.json");
    let s = fs::read_to_string(&path).ok()?;
    let _ = fs::remove_file(&path);
    serde_json::from_str(&s).ok()
}

// ---- CLI side ----

pub fn run(cmd: &str, args: &[String]) -> i32 {
    match go(cmd, args) {
        Ok(()) => 0,
        Err(e) => { eprintln!("{e}"); 2 }
    }
}

fn go(cmd: &str, args: &[String]) -> Result<(), String> {
    if args.iter().any(|a| a == "-h" || a == "--help") {
        println!("{HELP}");
        return Ok(());
    }
    let (seconds, out) = match cmd {
        "screenshot" => (0.0, args.first().cloned().unwrap_or_else(|| "rust-bar.png".into())),
        _ => {
            let s: f32 = args.first().and_then(|s| s.parse().ok()).filter(|s| *s > 0.0)
                .ok_or_else(|| format!("how many seconds?\n\n{HELP}"))?;
            (s, args.get(1).cloned().unwrap_or_else(|| "rust-bar.gif".into()))
        }
    };
    let out = std::path::absolute(&out).map_err(|e| e.to_string())?;
    let gif = out.extension().is_some_and(|e| e == "gif");
    if seconds > 0.0 && gif && Command::new("ffmpeg").arg("-version").output().is_err() {
        return Err("making a GIF needs ffmpeg; install it or record into a directory".into());
    }

    // Frames go to a scratch directory, except for a recording straight into a directory.
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    let into_dir = seconds > 0.0 && !gif;
    let dir = if into_dir { out.clone() } else { runtime_dir().join(format!("capture-{stamp}")) };
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let _ = fs::remove_file(dir.join("done"));

    let req = serde_json::to_string(&Request { dir: dir.clone(), seconds }).unwrap();
    let path = runtime_dir().join("capture.json");
    let tmp = runtime_dir().join(".capture.json.tmp");
    fs::write(&tmp, req).and_then(|_| fs::rename(&tmp, &path)).map_err(|e| e.to_string())?;

    if seconds > 0.0 { eprintln!("recording for {seconds} s..."); }
    let give_up = Instant::now() + Duration::from_secs_f32(seconds + 3.0);
    while !dir.join("done").exists() {
        if Instant::now() > give_up {
            let _ = fs::remove_file(&path);
            return Err("the bar didn't respond; is rust-bar running?".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = fs::remove_file(dir.join("done"));
    let mut frames: Vec<PathBuf> = fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten().map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
    frames.sort();
    if frames.is_empty() {
        return Err("no frames were captured".into());
    }

    let result = if into_dir {
        println!("{} frames in {}", frames.len(), out.display());
        Ok(())
    } else if !gif {
        fs::rename(&frames[0], &out).or_else(|_| fs::copy(&frames[0], &out).map(|_| ())).map_err(|e| e.to_string())
            .map(|_| println!("{}", out.display()))
    } else {
        make_gif(&dir, &frames, seconds, &out).map(|_| println!("{}", out.display()))
    };
    if !into_dir { let _ = fs::remove_dir_all(&dir); }
    result
}

/// Frames are named by their time in ms; each one lasts until the next.
fn make_gif(dir: &Path, frames: &[PathBuf], seconds: f32, out: &Path) -> Result<(), String> {
    let ms = |p: &PathBuf| p.file_stem().and_then(|s| s.to_str()).and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
    let end = (seconds * 1000.0) as u64;
    let mut list = String::from("ffconcat version 1.0\n");
    for (i, f) in frames.iter().enumerate() {
        let next = frames.get(i + 1).map(ms).unwrap_or(end.max(ms(f) + 100));
        list += &format!("file '{}'\nduration {:.3}\n", f.display(), (next.saturating_sub(ms(f))).max(1) as f64 / 1000.0);
    }
    list += &format!("file '{}'\n", frames.last().unwrap().display());
    let list_path = dir.join("frames.txt");
    fs::write(&list_path, list).map_err(|e| e.to_string())?;
    let status = Command::new("ffmpeg")
        .args(["-v", "error", "-y", "-f", "concat", "-safe", "0", "-i"]).arg(&list_path)
        .args(["-vf", "fps=30,split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a:diff_mode=rectangle",
               "-loop", "0"])
        .arg(out).status().map_err(|e| e.to_string())?;
    if status.success() { Ok(()) } else { Err("ffmpeg failed".into()) }
}
