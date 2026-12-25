//! The crate root error.

use std::{path::PathBuf, process::ExitCode};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("no iPad shows this window, and there is no {0} on this host")]
    NoProgram(String),
    #[error("{} does not exist", path.display())]
    NoFile { path: PathBuf, exit_code: u8 },
    /// The person did not let the clipboard out.
    #[error("the clipboard was not given")]
    Refused,
    #[error("no iPad is attached")]
    NotAttached,
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

impl Error {
    pub fn exit_code(&self) -> ExitCode {
        ExitCode::from(match self {
            Self::NoProgram(_) => 127,
            Self::NoFile { exit_code, .. } => *exit_code,
            _ => 1,
        })
    }
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;
