//! The crate root error.

use std::path::PathBuf;

/// Why the windows cannot be shown, or a link ended.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("cannot listen on {}: {source}", path.display())]
    Listen {
        path: PathBuf,
        source: std::io::Error,
    },
    /// The client broke the contract of the wire.
    #[error(transparent)]
    Wire(#[from] yebisu_scene_wire::Error),
    #[error("stream error: {0}")]
    Io(#[from] std::io::Error),
    /// A line of the debug protocol or a request that is not the JSON it
    /// should be.
    #[error("message is not valid: {0:?}")]
    Json(serde_json::error::Category),
    #[error("the first message is not a hello")]
    Hello,
    #[error("a line has more than {0} bytes")]
    Line(u64),
    /// Three broken messages within a minute.
    #[error("too many broken messages")]
    Strikes,
    /// The epoch of a resize or a resync does not come after the last one.
    #[error("epoch {got} does not follow {last}")]
    Epoch { got: u32, last: u32 },
}

impl From<serde_json::Error> for Error {
    fn from(error: serde_json::Error) -> Self {
        Self::Json(error.classify())
    }
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;
