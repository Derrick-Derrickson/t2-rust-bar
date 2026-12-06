//! KWin virtual desktops over the session D-Bus.

use super::Event;
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;
use zbus::blocking::{proxy::Builder, MessageIterator, Proxy};
use zbus::proxy::CacheProperties;
use zbus::{message::Type, MatchRule};

const DEST: &str = "org.kde.KWin";
const PATH: &str = "/VirtualDesktopManager";
const IFACE: &str = "org.kde.KWin.VirtualDesktopManager";

#[derive(Clone)]
pub struct Kde {
    proxy: Arc<Mutex<Option<Proxy<'static>>>>,
}

impl Kde {
    pub fn spawn(tx: Sender<Event>) -> Self {
        let kde = Kde { proxy: Arc::new(Mutex::new(None)) };
        let shared = kde.clone();
        thread::Builder::new().name("kde".into()).spawn(move || loop {
            if let Err(e) = shared.watch(&tx) {
                eprintln!("rust-bar: KWin connection: {e}");
            }
            *shared.proxy.lock().unwrap() = None;
            thread::sleep(Duration::from_secs(3));
        }).expect("spawn kde thread");
        kde
    }

    /// Blocks: sends the desktop list now and again on every change KWin announces.
    fn watch(&self, tx: &Sender<Event>) -> zbus::Result<()> {
        let conn = crate::bus::session()?;
        let proxy: Proxy<'static> = Builder::new(&conn)
            .destination(DEST)?.path(PATH)?.interface(IFACE)?
            .cache_properties(CacheProperties::No)
            .build()?;
        let rule = MatchRule::builder().msg_type(Type::Signal).interface(IFACE)?.path(PATH)?.build();
        let signals = MessageIterator::for_match_rule(rule, &conn, None)?;
        *self.proxy.lock().unwrap() = Some(proxy.clone());

        send_state(&proxy, tx)?;
        for msg in signals {
            msg?;
            send_state(&proxy, tx)?;
        }
        Ok(())
    }

    pub fn switch_to(&self, id: &str) {
        if let Some(p) = self.proxy.lock().unwrap().as_ref() {
            if let Err(e) = p.set_property("current", id) {
                eprintln!("rust-bar: switching desktop: {e}");
            }
        }
    }
}

fn send_state(proxy: &Proxy, tx: &Sender<Event>) -> zbus::Result<()> {
    let mut desktops: Vec<(u32, String, String)> = proxy.get_property("desktops")?;
    desktops.sort_by_key(|d| d.0);
    let current: String = proxy.get_property("current")?;
    let list = desktops.into_iter().map(|(_, id, name)| (id, name)).collect();
    let _ = tx.send(Event::Desktops { list, current });
    Ok(())
}
