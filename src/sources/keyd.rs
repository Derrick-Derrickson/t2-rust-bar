//! Client for rust-bar-keyd (the root helper): Fn/Cmd state in, key presses out.

use super::{Event, KeyMsg};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

const SOCKET: &str = "/run/rust-bar/keyd.sock";

#[derive(Clone)]
pub struct Keyd {
    out: Arc<Mutex<Option<UnixStream>>>,
}

impl Keyd {
    pub fn spawn(tx: Sender<Event>) -> Self {
        let keyd = Keyd { out: Arc::new(Mutex::new(None)) };
        let shared = keyd.clone();
        thread::Builder::new().name("keyd".into()).spawn(move || {
            let mut backoff = 1;
            let mut warned = false;
            loop {
                if let Ok(s) = UnixStream::connect(SOCKET) {
                    backoff = 1;
                    warned = false;
                    *shared.out.lock().unwrap() = s.try_clone().ok();
                    for line in BufReader::new(s).lines() {
                        let Ok(line) = line else { break };
                        let msg = match line.as_str() {
                            "fn 1" => KeyMsg::Fn(true),
                            "fn 0" => KeyMsg::Fn(false),
                            "meta 1" => KeyMsg::Meta(true),
                            "meta 0" => KeyMsg::Meta(false),
                            "other" => KeyMsg::Other,
                            _ => continue,
                        };
                        if tx.send(Event::Key(msg)).is_err() { return; }
                    }
                    *shared.out.lock().unwrap() = None;
                    let _ = tx.send(Event::Key(KeyMsg::Fn(false)));
                    let _ = tx.send(Event::Key(KeyMsg::Meta(false)));
                } else if !warned {
                    eprintln!("rust-bar: key helper not running ({SOCKET}); Fn/Cmd layers and key buttons are off");
                    warned = true;
                }
                thread::sleep(Duration::from_secs(backoff));
                backoff = (backoff * 2).min(60);
            }
        }).expect("spawn keyd thread");
        keyd
    }

    pub fn key(&self, code: u16, down: bool) {
        if let Some(s) = self.out.lock().unwrap().as_mut() {
            let _ = s.write_all(format!("key {code} {}\n", down as u8).as_bytes());
        }
    }
}
