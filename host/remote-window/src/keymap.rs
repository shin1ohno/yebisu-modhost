//! Which shortcut a key of the iPad's keyboard is.
//!
//! The keyboard is Apple's: its Command key is what `secondary` means to an
//! app on macOS, on another system Control is. So on a host that is no Mac,
//! Command and a key also find what is bound to Control and that key. The
//! keymap decides, not a guess:
//!
//! - what is bound to Command itself goes first;
//! - without a shortcut for Control nothing is translated, so the program in a
//!   terminal never gets a Control letter the person did not type. It gets
//!   nothing at all: such a key has no text;
//! - neither is a shortcut that a terminal has for itself, because those type;
//! - key handlers that read the modifiers themselves always hear Command.

use gpui::{KeyContext, Keystroke, Modifiers};

/// The key context of what shows a terminal, in Herdr and in its key files.
pub(crate) const TERMINAL: &str = "Terminal";

/// The keystroke to look for in the keymap in place of `pressed`. `focus` goes
/// from the window to what has the keyboard; `bound` counts the shortcuts of a
/// keystroke there.
pub(crate) fn meant(
    pressed: &Keystroke,
    focus: &[KeyContext],
    bound: &dyn Fn(&Keystroke, &[KeyContext]) -> usize,
) -> Option<Keystroke> {
    let modifiers = pressed.modifiers;
    if !modifiers.platform || modifiers.control || bound(pressed, focus) > 0 {
        return None;
    }
    let other = Keystroke {
        modifiers: Modifiers {
            control: true,
            platform: false,
            ..modifiers
        },
        ..pressed.clone()
    };
    let terminal = focus.iter().position(|context| context.contains(TERMINAL));
    let around = terminal.map_or(focus, |at| focus.split_at(at).0);
    let shortcuts = bound(&other, around);
    // Another number inside means that the terminal adds or switches off some.
    (shortcuts > 0 && bound(&other, focus) == shortcuts).then_some(other)
}

#[cfg(test)]
#[path = "keymap_tests.rs"]
mod tests;
