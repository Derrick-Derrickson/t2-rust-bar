//! D-Bus connections opened on our own socket.
//!
//! zbus's own `Connection::session()` connects through the `blocking` thread pool, whose idle
//! thread wakes every 500 ms forever. Connecting the socket ourselves avoids that pool entirely.

use std::os::unix::net::UnixStream;
use zbus::blocking::{connection::Builder, Connection};

fn connect(path: &str) -> zbus::Result<Connection> {
    let stream = UnixStream::connect(path).map_err(|e| zbus::Error::InputOutput(e.into()))?;
    #[allow(deprecated)] // only deprecated because of the tokio feature, which we do not use
    Builder::unix_stream(stream).build()
}

fn unix_path(address: &str) -> Option<&str> {
    address.split(';').find_map(|a| a.strip_prefix("unix:")?.split(',').find_map(|kv| kv.strip_prefix("path=")))
}

pub fn session() -> zbus::Result<Connection> {
    let from_env = std::env::var("DBUS_SESSION_BUS_ADDRESS").ok().and_then(|a| unix_path(&a).map(String::from));
    let path = from_env.or_else(|| std::env::var("XDG_RUNTIME_DIR").ok().map(|d| format!("{d}/bus")))
        .ok_or_else(|| zbus::Error::Address("no session bus address".into()))?;
    connect(&path)
}

pub fn system() -> zbus::Result<Connection> {
    connect("/run/dbus/system_bus_socket")
}
