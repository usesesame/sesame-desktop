// Small local transport between the browser native host and the running app.
// The pipe rejects remote clients; its DACL grants access only to LocalSystem and the current Windows account.

#[cfg(not(any(windows, target_os = "linux")))]
use std::{io, path::Path};
#[cfg(not(any(windows, target_os = "linux")))]
use zeroize::Zeroizing;

pub use crate::browser_pairing::MAX_PIPE_MESSAGE_BYTES;

static LISTENING: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn listening() -> bool {
    LISTENING.load(std::sync::atomic::Ordering::Acquire)
}

fn trial() -> bool {
    env!("CARGO_PKG_NAME") == "sesame-lattice"
}

static SERVED_ELSEWHERE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static TERMINAL_SERVED_ELSEWHERE: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// True once another Sesame already held the connection when this one tried to take it.
pub fn served_elsewhere() -> bool {
    SERVED_ELSEWHERE.load(std::sync::atomic::Ordering::Relaxed)
}

pub fn terminal_served_elsewhere() -> bool {
    TERMINAL_SERVED_ELSEWHERE.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::launching_browser;
#[cfg(windows)]
pub use windows::{
    open_terminal_request, request, serve_forever, serve_terminal, PipePeer, TerminalClient,
    TerminalConnection,
};

#[cfg(target_os = "linux")]
mod unix;
#[cfg(target_os = "linux")]
pub use unix::{
    open_terminal_request, request, serve_forever, serve_terminal, PipePeer, TerminalClient,
    TerminalConnection,
};

#[cfg(not(any(windows, target_os = "linux")))]
pub fn request(_payload: &[u8]) -> io::Result<Zeroizing<Vec<u8>>> {
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "browser filling is not supported on this operating system",
    ))
}

#[cfg(not(any(windows, target_os = "linux")))]
pub struct PipePeer;

#[cfg(not(any(windows, target_os = "linux")))]
impl PipePeer {
    pub fn is_connected(&self) -> bool {
        false
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn serve_forever<F>(_expected_client: &Path, _handler: F) -> io::Result<()>
where
    F: Fn(Vec<u8>, &PipePeer) -> Zeroizing<Vec<u8>> + Send + Sync + 'static,
{
    Err(io::Error::new(
        io::ErrorKind::Unsupported,
        "browser filling is not supported on this operating system",
    ))
}
