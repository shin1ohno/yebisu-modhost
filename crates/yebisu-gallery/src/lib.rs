//! The Herdr gallery on a host: its index, the files of an entry, what reading
//! them tells, where they belong in Herdr's window, and installing and removing
//! them. Nothing here runs code of the gallery or shows anything; that is
//! `yebisu-serve`'s part.
//!
//! The order is always the same. [`index`] knows the entries, [`store`] fetches
//! their files by commit, [`place`] plans, [`content`] hashes what the plan would
//! install, [`scan`], [`tools`] and [`licence`] describe it, the person approves
//! that hash ([`state`]), and [`install`] writes it into Herdr's app home.

pub mod content;
mod disk;
mod error;
pub mod index;
pub mod install;
pub mod licence;
mod memory;
pub mod packages;
pub mod place;
mod program;
pub mod scan;
pub mod setup;
pub mod state;
pub mod store;
pub mod tools;
pub mod tree;

pub use disk::{copy_all, is_same, read_json, remove, write, write_json};
pub use error::{Error, Result};

/// A text of the gallery for the person: without control characters, and with an
/// ellipsis where it is longer than `most` characters.
pub fn shorten(text: &str, most: usize) -> String {
    let is_shown = |c: &char| *c == '\n' || !c.is_control() && !is_direction(*c);
    let mut shown = text.trim().chars().filter(is_shown);
    let mut out: String = shown.by_ref().take(most).collect();
    if shown.next().is_some() {
        out.pop();
        out.push('…');
    }
    out
}

/// A text of the gallery as it is, for what the person approves: a character that would
/// not be seen, or that hides or moves others, stands there by its number.
pub fn visible(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '\n' | '\t') || !c.is_control() && !is_direction(c) && !is_unseen(c) {
            out.push(c);
        } else {
            out += &c.escape_unicode().to_string();
        }
    }
    out
}

/// Characters without a width, and blank ones that no editor tells from a space.
fn is_unseen(c: char) -> bool {
    matches!(c, '\u{ad}' | '\u{34f}' | '\u{61c}' | '\u{115f}' | '\u{1160}' | '\u{17b4}' | '\u{17b5}'
        | '\u{180b}'..='\u{180e}' | '\u{200b}'..='\u{200d}' | '\u{2028}' | '\u{2029}'
        | '\u{2060}'..='\u{2065}' | '\u{206a}'..='\u{206f}' | '\u{3164}' | '\u{feff}' | '\u{ffa0}'
        | '\u{fff0}'..='\u{fffb}' | '\u{e0000}'..='\u{e0fff}')
}

/// Characters that make a text read in another order than it is written.
fn is_direction(c: char) -> bool {
    matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
}

#[cfg(test)]
mod disk_tests;
#[cfg(test)]
mod patterns_tests;
#[cfg(test)]
#[path = "lib_tests.rs"]
mod tests;
#[cfg(test)]
mod world;
