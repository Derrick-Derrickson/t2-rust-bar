//! Media players over MPRIS: which one to show, what it's playing, and remote control.

use super::Event;
use std::collections::HashMap;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use tiny_skia::Pixmap;
use zbus::blocking::{fdo::DBusProxy, Connection, MessageIterator, Proxy};
use zbus::proxy::CacheProperties;
use zbus::zvariant::OwnedValue;
use zbus::{message::Type, MatchRule};

const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";

#[derive(Clone)]
pub struct MediaInfo {
    pub bus: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub length_us: i64,
    pub position_us: i64,
    pub at: Instant,
    pub rate: f64,
    pub art_url: String,
    pub art: Option<Arc<Pixmap>>,
}

impl MediaInfo {
    pub fn position(&self, now: Instant) -> i64 {
        let p = if self.playing {
            self.position_us + ((now - self.at).as_secs_f64() * 1e6 * self.rate) as i64
        } else {
            self.position_us
        };
        if self.length_us > 0 { p.clamp(0, self.length_us) } else { p.max(0) }
    }
    fn same(&self, o: &MediaInfo) -> bool {
        self.bus == o.bus && self.title == o.title && self.artist == o.artist && self.playing == o.playing
            && self.length_us == o.length_us && self.art_url == o.art_url && self.rate == o.rate
            && (self.position(o.at) - o.position_us).abs() < 1_500_000
    }
}

#[derive(Clone)]
pub struct Mpris {
    conn: Arc<Mutex<Option<Connection>>>,
    current: Arc<Mutex<Option<String>>>,
}

impl Mpris {
    pub fn spawn(tx: Sender<Event>) -> Self {
        let m = Mpris { conn: Arc::new(Mutex::new(None)), current: Arc::new(Mutex::new(None)) };
        let shared = m.clone();
        thread::Builder::new().name("mpris".into()).spawn(move || loop {
            if let Err(e) = shared.watch(&tx) {
                eprintln!("rust-bar: MPRIS: {e}");
            }
            *shared.conn.lock().unwrap() = None;
            thread::sleep(Duration::from_secs(5));
        }).expect("spawn mpris thread");
        m
    }

    fn watch(&self, tx: &Sender<Event>) -> zbus::Result<()> {
        let conn = crate::bus::session()?;
        let dbus = DBusProxy::new(&conn)?;
        dbus.add_match_rule(MatchRule::builder().msg_type(Type::Signal).path(PATH)?.build())?;
        dbus.add_match_rule(MatchRule::builder().msg_type(Type::Signal).sender("org.freedesktop.DBus")?
            .member("NameOwnerChanged")?.arg0ns("org.mpris.MediaPlayer2")?.build())?;
        let msgs = MessageIterator::from(&conn);
        *self.conn.lock().unwrap() = Some(conn.clone());

        let mut last: Option<MediaInfo> = None;
        let mut art_cache: (String, Option<Arc<Pixmap>>) = (String::new(), None);
        let mut refresh = |last: &mut Option<MediaInfo>| -> zbus::Result<()> {
            let info = self.pick(&conn, &dbus, &mut art_cache)?;
            let changed = match (&info, &*last) {
                (Some(a), Some(b)) => !a.same(b),
                (None, None) => false,
                _ => true,
            };
            if changed {
                *last = info.clone();
                let _ = tx.send(Event::Media(info));
            }
            Ok(())
        };
        refresh(&mut last)?;
        for msg in msgs {
            let msg = msg?;
            if msg.message_type() == Type::Signal {
                refresh(&mut last)?;
            }
        }
        Ok(())
    }

    /// Choose a player: one that's playing, else the one we showed before, else any.
    fn pick(&self, conn: &Connection, dbus: &DBusProxy, art: &mut (String, Option<Arc<Pixmap>>))
        -> zbus::Result<Option<MediaInfo>>
    {
        let names: Vec<String> = dbus.list_names()?.into_iter().map(|n| n.to_string())
            .filter(|n| n.starts_with(PREFIX)).collect();
        let mut infos: Vec<MediaInfo> = names.iter().filter_map(|n| read_player(conn, n).ok()).collect();
        let prev = self.current.lock().unwrap().clone();
        infos.sort_by_key(|i| (!i.playing, Some(&i.bus) != prev.as_ref()));
        let Some(mut info) = infos.into_iter().next() else {
            *self.current.lock().unwrap() = None;
            return Ok(None);
        };
        if art.0 != info.art_url {
            *art = (info.art_url.clone(), load_art(&info.art_url));
        }
        info.art = art.1.clone();
        *self.current.lock().unwrap() = Some(info.bus.clone());
        Ok(Some(info))
    }

    /// `method` is "PlayPause", "Next", "Previous" or "Raise".
    pub fn call(&self, method: &'static str) {
        let (Some(conn), Some(bus)) = (self.conn.lock().unwrap().clone(), self.current.lock().unwrap().clone()) else {
            return;
        };
        let iface = if method == "Raise" { "org.mpris.MediaPlayer2" } else { PLAYER };
        thread::spawn(move || {
            if let Err(e) = conn.call_method(Some(bus.as_str()), PATH, Some(iface), method, &()) {
                eprintln!("rust-bar: MPRIS {method}: {e}");
            }
        });
    }
}

fn read_player(conn: &Connection, bus: &str) -> zbus::Result<MediaInfo> {
    let p: Proxy = zbus::blocking::proxy::Builder::new(conn)
        .destination(bus.to_string())?.path(PATH)?.interface(PLAYER)?
        .cache_properties(CacheProperties::No).build()?;
    let status: String = p.get_property("PlaybackStatus")?;
    let meta: HashMap<String, OwnedValue> = p.get_property("Metadata").unwrap_or_default();
    let s = |k: &str| meta.get(k).and_then(|v| String::try_from(v.clone()).ok()).unwrap_or_default();
    let artist = meta.get("xesam:artist")
        .and_then(|v| Vec::<String>::try_from(v.clone()).ok()).map(|a| a.join(", "))
        .unwrap_or_default();
    let length_us = meta.get("mpris:length").and_then(|v| {
        i64::try_from(v.clone()).ok().or_else(|| u64::try_from(v.clone()).ok().map(|u| u as i64))
    }).unwrap_or(0);
    Ok(MediaInfo {
        bus: bus.to_string(),
        title: s("xesam:title"),
        artist,
        playing: status == "Playing",
        length_us,
        position_us: p.get_property::<i64>("Position").unwrap_or(0),
        at: Instant::now(),
        rate: p.get_property::<f64>("Rate").unwrap_or(1.0),
        art_url: s("mpris:artUrl"),
        art: None,
    })
}

/// Album art from a local file (file:// URL); remote URLs are not fetched.
fn load_art(url: &str) -> Option<Arc<Pixmap>> {
    let path = url.strip_prefix("file://")?;
    let path = path.replace("%20", " ");
    crate::sources::watch::load_image(std::path::Path::new(&path), 96).map(Arc::new)
}
