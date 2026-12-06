//! File watching (inotify): the config file, and the flex zone directory.
//!
//! Flex zone: any program drops files into $XDG_RUNTIME_DIR/rust-bar/flex/:
//!   <name>.png / <name>.jpg   an image (scaled to fit the zone; exact size in ../flex-size)
//!   <name>.json               {"text": "...", "progress": 0.0-1.0, "color": "#rrggbb", "ttl": seconds}
//! Write to a temp file and rename it into place. Delete the files to remove the item.

use super::Event;
use crate::gfx::Rgb;
use std::collections::HashMap;
use std::ffi::CString;
use std::fs;
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;

#[derive(Clone)]
pub struct FlexItem {
    pub name: String,
    pub text: Option<String>,
    pub progress: Option<f32>,
    pub color: Option<Rgb>,
    pub image: Option<Arc<Pixmap>>,
    pub expires: Option<Instant>,
}

#[derive(serde::Deserialize, Default)]
struct FlexJson {
    text: Option<String>,
    progress: Option<f32>,
    color: Option<String>,
    ttl: Option<f64>,
}

pub fn config_dir() -> PathBuf {
    let base = std::env::var("XDG_CONFIG_HOME").map(PathBuf::from)
        .unwrap_or_else(|_| PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(".config"));
    base.join("rust-bar")
}

pub fn runtime_dir() -> PathBuf {
    let base = std::env::var("XDG_RUNTIME_DIR").unwrap_or_else(|_| format!("/run/user/{}", unsafe { libc::getuid() }));
    PathBuf::from(base).join("rust-bar")
}

pub fn flex_dir() -> PathBuf {
    runtime_dir().join("flex")
}

pub fn spawn(tx: Sender<Event>) -> std::io::Result<()> {
    let (cfg, flex) = (config_dir(), flex_dir());
    fs::create_dir_all(&cfg)?;
    fs::create_dir_all(&flex)?;

    let fd = unsafe { libc::inotify_init1(libc::IN_CLOEXEC) };
    if fd < 0 {
        return Err(std::io::Error::last_os_error());
    }
    let mask = libc::IN_CLOSE_WRITE | libc::IN_MOVED_TO | libc::IN_MOVED_FROM | libc::IN_DELETE;
    let add = |p: &Path| unsafe {
        let c = CString::new(p.as_os_str().as_bytes()).unwrap();
        libc::inotify_add_watch(fd, c.as_ptr(), mask)
    };
    let (wd_cfg, wd_flex, wd_run) = (add(&cfg), add(&flex), add(&runtime_dir()));

    // Items already present at startup.
    let mut names: Vec<String> = fs::read_dir(&flex)?.flatten()
        .filter_map(|e| item_name(&e.file_name().to_string_lossy())).collect();
    names.dedup();
    for n in names {
        let _ = tx.send(load_flex(&flex, &n));
    }

    thread::Builder::new().name("watch".into()).spawn(move || {
        let mut buf = [0u8; 8192];
        loop {
            let n = unsafe { libc::read(fd, buf.as_mut_ptr() as *mut libc::c_void, buf.len()) };
            if n <= 0 {
                if std::io::Error::last_os_error().kind() == std::io::ErrorKind::Interrupted { continue; }
                return;
            }
            let mut off = 0usize;
            let mut seen = HashMap::new();
            while off + 16 <= n as usize {
                let wd = i32::from_ne_bytes(buf[off..off + 4].try_into().unwrap());
                let len = u32::from_ne_bytes(buf[off + 12..off + 16].try_into().unwrap()) as usize;
                let name = String::from_utf8_lossy(&buf[off + 16..off + 16 + len]).trim_end_matches('\0').to_string();
                off += 16 + len;
                if wd == wd_cfg && name == "config.toml" {
                    seen.insert("\0config".to_string(), ());
                } else if wd == wd_run && name == "capture.json" {
                    seen.insert("\0capture".to_string(), ());
                } else if wd == wd_flex {
                    if let Some(item) = item_name(&name) {
                        seen.insert(item, ());
                    }
                }
            }
            for name in seen.into_keys() {
                let ev = match name.as_str() {
                    "\0config" => Event::ConfigChanged,
                    "\0capture" => Event::CaptureRequest,
                    _ => load_flex(&flex, &name),
                };
                if tx.send(ev).is_err() { return; }
            }
        }
    })?;
    Ok(())
}

fn item_name(file: &str) -> Option<String> {
    if file.starts_with('.') { return None; }
    let (stem, ext) = file.rsplit_once('.')?;
    matches!(ext, "png" | "jpg" | "jpeg" | "json").then(|| stem.to_string())
}

fn load_flex(dir: &Path, name: &str) -> Event {
    let json_path = dir.join(format!("{name}.json"));
    let img_path = ["png", "jpg", "jpeg"].iter().map(|e| dir.join(format!("{name}.{e}"))).find(|p| p.exists());
    let json: Option<FlexJson> = fs::read_to_string(&json_path).ok().and_then(|s| serde_json::from_str(&s).ok());
    if json.is_none() && img_path.is_none() {
        return Event::FlexRemove(name.to_string());
    }
    let j = json.unwrap_or_default();
    let now = Instant::now();
    Event::FlexSet(FlexItem {
        name: name.to_string(),
        text: j.text,
        progress: j.progress.map(|p| p.clamp(0.0, 1.0)),
        color: j.color.as_deref().and_then(Rgb::hex),
        image: img_path.and_then(|p| load_image(&p, 240)).map(Arc::new),
        expires: j.ttl.filter(|t| *t > 0.0).map(|t| now + Duration::from_secs_f64(t)),
    })
}

/// Decode a PNG/JPEG, shrinking it so neither side exceeds `max` px.
pub fn load_image(path: &Path, max: u32) -> Option<Pixmap> {
    to_pixmap(image::open(path).ok()?, max)
}

pub fn to_pixmap(img: image::DynamicImage, max: u32) -> Option<Pixmap> {
    let img = if img.width() > max || img.height() > max {
        img.resize(max, max, image::imageops::FilterType::Triangle)
    } else {
        img
    };
    let rgba = img.to_rgba8();
    let mut pix = Pixmap::new(rgba.width(), rgba.height())?;
    for (dst, src) in pix.pixels_mut().iter_mut().zip(rgba.pixels()) {
        let [r, g, b, a] = src.0;
        let m = |c: u8| ((c as u16 * a as u16 + 127) / 255) as u8;
        *dst = tiny_skia::PremultipliedColorU8::from_rgba(m(r), m(g), m(b), a)?;
    }
    Some(pix)
}
