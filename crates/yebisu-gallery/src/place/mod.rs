//! Finds where a gallery entry belongs in Herdr's window, by fixed rules and
//! without running anything of it.
//!
//! [`Planner::plan`] reads an entry and says what goes where: the mods it has
//! and needs, its layouts and keys, and the ways in to it, the best first. The
//! finders, strongest first: a layout in the same repository that shows the mod;
//! a layout snippet in the documents; a sentence that says what it replaces;
//! code that is a copy of a shipped mod; what the code reads; its name; its
//! words.

pub(crate) mod beside;
pub(crate) mod borrow;
pub mod code;
pub(crate) mod companions;
pub mod docs;
pub(crate) mod draft;
pub mod files;
pub mod json;
pub mod layout;
pub mod names;
pub mod needs;
pub(crate) mod patches;
pub mod plan;
mod prune;
pub(crate) mod roles;
pub(crate) mod set;
pub(crate) mod shown;
pub(crate) mod snippets;
pub(crate) mod spot;
pub(crate) mod tab_bar;
pub mod text;
pub(crate) mod ways;
pub mod window;
pub(crate) mod windows;
pub mod words;

pub use borrow::Source;
pub use needs::{Index, Known, Shelf};
pub use plan::{Choice, Entry, Foreign, Kind, MOST_MODS, ModFolder, Plan, Planner, Shipped, Way};
pub use ways::slug;
