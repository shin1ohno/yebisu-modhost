//! The badge on the app's icon, which mods set with `setBadge`.
//!
//! Herdr does not tell GPUI of it. On macOS it writes it on the app's tile of
//! the Dock, where it can be read again. On other systems Herdr drops what a mod
//! says (its `src/badge.rs`), and as Herdr is not changed here, there is nothing
//! to send from such a host.

use yebisu_scene_wire::{HostControl, limits::MAX_BADGE_BYTES};

/// How often the tile is looked at.
#[cfg(target_os = "macos")]
pub(crate) const LOOK: std::time::Duration = std::time::Duration::from_secs(1);

/// The message for a badge, as much of it as fits.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub(crate) fn message(text: &str) -> HostControl {
    let mut end = text.len().min(MAX_BADGE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    HostControl::Badge {
        text: text.split_at(end).0.to_owned(),
    }
}

/// What the tile says now. Asking for the application would make one, and with
/// it a connection to the screen; so without one there is no badge.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
pub(crate) fn shown() -> String {
    use objc2::{MainThreadMarker, runtime::AnyObject};
    use objc2_app_kit::NSApplication;

    unsafe extern "C" {
        static NSApp: *const AnyObject;
    }
    let Some(main) = MainThreadMarker::new() else {
        return String::new();
    };
    // SAFETY: AppKit's own variable. It is written once, on this thread.
    if unsafe { NSApp }.is_null() {
        return String::new();
    }
    let tile = NSApplication::sharedApplication(main).dockTile();
    tile.badgeLabel()
        .map(|label| label.to_string())
        .unwrap_or_default()
}

#[cfg(test)]
#[path = "badge_tests.rs"]
mod tests;
