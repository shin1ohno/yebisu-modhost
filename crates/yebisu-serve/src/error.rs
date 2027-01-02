//! The crate root error. Most of its texts are shown to the person.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}\n\n{usage}", usage = crate::USAGE)]
    Usage(String),
    /// The person's home folder is not known.
    #[error("HOME is not set")]
    Home,
    #[error("yebisu-window is not beside yebisu-modhost; looked in {}", list(.0))]
    Parts(Vec<PathBuf>),
    /// The system limits how long the path of a socket may be.
    #[error("the path {} is too long for a socket", .0.display())]
    SocketPath(PathBuf),
    #[error("yebisu-modhost already runs for this user")]
    Running,
    #[error("yebisu-modhost did not start; see {}", .0.display())]
    NotStarted(PathBuf),
    #[error("this yebisu-modhost does not speak protocol {0}; update it")]
    Protocol(String),
    /// Herdr's window does not run, or not yet.
    #[error("Herdr's window is not there yet")]
    NoWindow,
    /// What Herdr answered to a command.
    #[error("Herdr says: {0}")]
    Herdr(String),
    /// Something the person asked for that cannot be done; the text says why.
    #[error("{0}")]
    Refused(String),
    /// The first message of a client has to be a hello.
    #[error("the first message is not a hello")]
    Hello,
    #[error("{program} failed: {why}")]
    Program { program: String, why: String },
    #[error(transparent)]
    Gallery(#[from] yebisu_gallery::Error),
    #[error(transparent)]
    Wire(#[from] yebisu_scene_wire::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

fn list(paths: &[PathBuf]) -> String {
    let paths: Vec<String> = paths
        .iter()
        .map(|path| path.display().to_string())
        .collect();
    paths.join(", ")
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;
