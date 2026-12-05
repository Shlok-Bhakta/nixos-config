// One connection to each bus for the whole shell. Every service thread
// shares them (a zbus Connection is cheap to clone and safe across threads),
// so there is one socket and one reader thread per bus instead of one per
// service.
use std::sync::OnceLock;
use zbus::Connection;

static SYSTEM: OnceLock<Option<Connection>> = OnceLock::new();
static SESSION: OnceLock<Option<Connection>> = OnceLock::new();

/// Connects both buses; call once before starting services.
pub fn open() {
    SYSTEM.get_or_init(|| futures_lite::future::block_on(Connection::system()).ok());
    SESSION.get_or_init(|| futures_lite::future::block_on(Connection::session()).ok());
}

pub fn system() -> Option<Connection> {
    SYSTEM.get().cloned().flatten()
}

pub fn session() -> Option<Connection> {
    SESSION.get().cloned().flatten()
}
