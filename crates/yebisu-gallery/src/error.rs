//! The crate root error. Its texts are shown to the person.

use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// herdr-app's folder `defaults` is not where it should be.
    #[error("Herdr's own layout cannot be read: {}", .0.display())]
    Defaults(PathBuf),
    /// A folder of an entry is larger than any mod needs.
    #[error("{} is too large to install", .0.display())]
    TooLarge(PathBuf),
    /// No entry of the gallery brings so many.
    #[error("it brings {0} mods, more than this host installs at once")]
    TooMany(usize),
    /// Its files are made so that reading them takes for ever.
    #[error("reading its files takes too long, so this host leaves it alone")]
    TooSlow,
    /// Something writes into the app home all the time.
    #[error("Herdr's folder changes all the time, so nothing can be installed")]
    Restless,
    /// A file of an entry has its place where another one is.
    #[error("{0} is already there from something else, so this entry would use that one")]
    Taken(String),
    /// The files that arrived are not those of the commit that was asked for.
    #[error("the repository sent another commit than the gallery names")]
    Commit,
    #[error("the gallery's index {0}")]
    Index(&'static str),
    /// There is no index on this host yet; why, if a try failed.
    #[error("this host has no list of the gallery yet{}", because(.0))]
    NoIndex(String),
    #[error("{name}: {why}")]
    Program { name: &'static str, why: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

fn because(why: &str) -> String {
    if why.is_empty() {
        String::new()
    } else {
        format!(": {why}")
    }
}

/// The crate's result, with [`Error`] by default.
pub type Result<T, E = Error> = std::result::Result<T, E>;
