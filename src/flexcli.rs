//! `rust-bar flex`: put things in the flex zone from scripts.

use crate::sources::watch::{flex_dir, runtime_dir};
use std::fs;
use std::path::Path;

const HELP: &str = "\
rust-bar flex <name> [--text TEXT] [--progress 0..1] [--color #rrggbb] [--ttl SECONDS] [--image FILE]
rust-bar flex <name> --clear
rust-bar flex --size        print the zone size (WxH) for images

Each <name> is one item; writing it again updates it. The newest item shows; tap the zone to cycle.
Without the CLI: write <name>.json / <name>.png into $XDG_RUNTIME_DIR/rust-bar/flex/ (rename into place).";

pub fn run(args: &[String]) -> i32 {
    match go(args) {
        Ok(()) => 0,
        Err(e) => { eprintln!("{e}"); 2 }
    }
}

fn atomic_write(path: &Path, data: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_file_name(format!(".{}.tmp", path.file_name().unwrap().to_string_lossy()));
    fs::write(&tmp, data)?;
    fs::rename(tmp, path)
}

fn go(args: &[String]) -> Result<(), String> {
    let Some(name) = args.first() else { return Err(HELP.into()) };
    match name.as_str() {
        "-h" | "--help" => { println!("{HELP}"); return Ok(()); }
        "--size" => {
            let s = fs::read_to_string(runtime_dir().join("flex-size")).map_err(|_| "rust-bar isn't running (or has no flex zone)")?;
            print!("{s}");
            return Ok(());
        }
        n if n.starts_with('-') || n.contains('/') || n.starts_with('.') => return Err(format!("bad name {n:?}\n\n{HELP}")),
        _ => {}
    }
    let dir = flex_dir();
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    let mut json = serde_json::Map::new();
    let mut image = None;
    let mut it = args[1..].iter();
    while let Some(flag) = it.next() {
        let mut val = || it.next().cloned().ok_or(format!("{flag} needs a value"));
        match flag.as_str() {
            "--clear" => {
                for ext in ["json", "png", "jpg", "jpeg"] {
                    let _ = fs::remove_file(dir.join(format!("{name}.{ext}")));
                }
                return Ok(());
            }
            "--text" => { json.insert("text".into(), val()?.into()); }
            "--color" => { json.insert("color".into(), val()?.into()); }
            "--progress" => { json.insert("progress".into(), val()?.parse::<f64>().map_err(|e| e.to_string())?.into()); }
            "--ttl" => { json.insert("ttl".into(), val()?.parse::<f64>().map_err(|e| e.to_string())?.into()); }
            "--image" => image = Some(val()?),
            other => return Err(format!("unknown option {other}\n\n{HELP}")),
        }
    }
    if let Some(img) = image {
        let ext = Path::new(&img).extension().and_then(|e| e.to_str()).unwrap_or("png").to_lowercase();
        let ext = if ext == "jpeg" { "jpg".to_string() } else { ext };
        if !["png", "jpg"].contains(&ext.as_str()) { return Err("images must be .png or .jpg".into()); }
        for other in ["png", "jpg"] {
            if other != ext { let _ = fs::remove_file(dir.join(format!("{name}.{other}"))); }
        }
        let data = fs::read(&img).map_err(|e| format!("{img}: {e}"))?;
        atomic_write(&dir.join(format!("{name}.{ext}")), &data).map_err(|e| e.to_string())?;
    }
    if !json.is_empty() {
        let data = serde_json::to_vec(&json).unwrap();
        atomic_write(&dir.join(format!("{name}.json")), &data).map_err(|e| e.to_string())?;
    }
    Ok(())
}
