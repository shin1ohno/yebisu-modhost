//! The resident program of a host: it keeps Herdr's windows between connections of
//! yebisu on the iPad and answers for the gallery. The contract with the client is
//! docs/remote-scene.md in yebisu.
//!
//! `attach` ([`attach`]) is what the iPad runs over SSH. It relays to `serve`, a
//! process of its own: [`house`] takes the client in, [`window`] keeps
//! `yebisu-window` running, [`gallery`] answers what is about the gallery, and
//! everything else passes through.

mod attach;
mod client;
mod commands;
mod contents;
mod error;
mod gallery;
mod herdr;
mod house;
mod isolation;
#[cfg(target_os = "linux")]
mod keeper;
mod log;
mod picture;
mod places;
mod processes;
mod seed;
mod service;
mod shell;
mod sign;
mod tee;
mod window;

pub use commands::{USAGE, knows, run};
pub use error::{Error, Result};

use commands::herdr_version;
