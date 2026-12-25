//! Finds where a gallery entry belongs in Herdr's window, by fixed rules and
//! without running anything of it.
//!
//! [`Planner::plan`] reads an entry and says what goes where: the mods it has
//! and needs, its layouts and keys, and the ways in to it, the best first. The
//! finders, strongest first: a layout in the same repository that shows the mod;
//! a layout snippet in the documents; a sentence that says what it replaces;
//! code that is a copy of a shipped mod; what the code reads; its name; its
//! words.

pub mod code;
pub mod docs;
pub mod files;
pub mod json;
pub mod layout;
pub mod names;
pub mod needs;
pub mod plan;
mod prune;
pub(crate) mod shown;
pub(crate) mod spot;
pub mod text;
pub(crate) mod ways;
pub mod window;
pub mod words;

pub use needs::{Index, Known, Shelf};
pub use plan::{Entry, Foreign, Kind, ModFolder, Plan, Planner, Shipped, Way};
pub use ways::slug;
