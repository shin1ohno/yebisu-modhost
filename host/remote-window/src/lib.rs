//! A GPUI platform whose windows are shown by a client of yebisu's remote
//! scene (docs/remote-scene.md there): the app lays out and paints as on any
//! desktop, and its paint operations go to the client instead of a GPU.
//!
//! ```text
//! client -> link (reader) -> events, in order -> shared -> input -> GPUI
//! GPUI   -> window -> convert -> outbox (newest scene) -> link (writer) -> client
//! ```
//!
//! The main thread never waits for the client: a scene that cannot leave yet
//! is not painted at all, and encoding, compression and writing have a thread
//! of their own.

mod atlas;
mod badge;
mod campaign;
mod convert;
mod coverage;
mod debug;
mod error;
mod files;
mod input;
mod keymap;
mod link;
mod notes;
mod outbox;
mod outline;
mod pickers;
mod platform;
mod priority;
mod protocol;
mod requests;
mod shared;
mod window;

use std::{path::Path, path::PathBuf, rc::Rc};

use gpui::Platform;

pub use error::{Error, Result};

/// The variable that names the socket for clients. Programs that the app starts
/// inherit it, so the shims find the socket too.
pub const SOCKET_VARIABLE: &str = "YEBISU_REMOTE";

/// Where to listen, if the windows are to be shown by a client.
pub fn socket() -> Option<PathBuf> {
    std::env::var_os(SOCKET_VARIABLE)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
}

/// `inner` with its windows shown by whoever connects to `socket`. `inner` has
/// to work without a display.
pub fn platform(inner: Rc<dyn Platform>, socket: &Path) -> Result<Rc<dyn Platform>> {
    let link = link::Link::listen(socket)?;
    priority::lower_children();
    Ok(Rc::new(platform::RemotePlatform::new(inner, link)))
}
