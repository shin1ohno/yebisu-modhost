//! Programs that mods start give way to the windows.
//!
//! Herdr lets a view draw for 50 ms by the clock and shows an error in its place
//! when it takes longer. With a build of a mod on every core the drawing waits
//! for them, so what a mod starts gets a lower priority from its first moment
//! on, and so does everything that this starts in turn.
#![allow(unsafe_code)]

/// As `nice` without a number.
const LESS: libc::c_int = 10;

/// Runs in the new process, between `fork` and `exec`: only what a signal
/// handler may do is allowed here.
extern "C" fn give_way() {
    // SAFETY: `nice` takes a number and changes only this process. If the system
    // refuses, the program runs as before.
    let _ = unsafe { libc::nice(LESS) };
}

/// For every program that is started with `fork`, which Herdr does for mods
/// because it gives them a session of their own. Herdr's core, in which the
/// terminals live, is started with `posix_spawn` and stays as it is.
pub(crate) fn lower_children() {
    // SAFETY: the function stays as long as the program and keeps to the rule
    // above.
    let refused = unsafe { libc::pthread_atfork(None, None, Some(give_way)) };
    if refused != 0 {
        log::warn!("yebisu: programs of mods run with the priority of the window: {refused}");
    }
}

#[cfg(test)]
#[path = "priority_tests.rs"]
mod tests;
