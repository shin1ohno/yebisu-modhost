//! A small program between the resident one and the window. On Linux a process
//! that loses its parent goes to the nearest one above it that asked for such, so
//! with this one in between nothing of a mod leaves the tree by detaching itself,
//! whatever it does to its group, its session and its variables. Other systems
//! have nothing like it.
//!
//! It starts the window, and when that ends, it ends everything else that is left
//! but the core and what runs in its terminals. Only then it ends itself.

use std::{
    collections::BTreeSet,
    ffi::OsString,
    os::unix::process::ExitStatusExt,
    process::Command,
    sync::mpsc::{RecvTimeoutError, Sender, channel},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, WaitOptions, getpid, kill_process, set_child_subreaper, wait};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    iterator::Signals,
};

use crate::{
    Error, Result,
    processes::{self, MARK, Process},
};

/// The command's name; only the resident program uses it.
pub const COMMAND: &str = "keep-window";
/// How often it looks what runs in the terminals. One of these that leaves the tree
/// later still counts as the person's.
const LOOK: Duration = Duration::from_secs(5);
/// How long the window has after it was told to end.
const GRACE: Duration = Duration::from_millis(1500);
/// A program can start others while it is ended.
const ROUNDS: usize = 20;

enum Event {
    /// With the code that a shell would tell.
    Ended(i32),
    Told,
}

/// Runs the window to its end.
pub fn keep(program: &str, args: &[&str]) -> Result<i32> {
    let own = getpid();
    set_child_subreaper(Some(own)).map_err(std::io::Error::from)?;
    let (send, events) = channel();
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
    let told = send.clone();
    thread::spawn(move || {
        for _ in signals.forever() {
            let _ = told.send(Event::Told);
        }
    });
    let window = Command::new(program).args(args).spawn()?;
    let window = i32::try_from(window.id()).ok().and_then(Pid::from_raw);
    let window = window.ok_or_else(|| Error::Program {
        program: program.to_owned(),
        why: "has no number".to_owned(),
    })?;
    thread::spawn(move || reap(window, &send));

    let own = own.as_raw_nonzero().get();
    let mark = std::env::var_os(MARK).unwrap_or_else(OsString::new);
    let mark = mark.to_string_lossy();
    let mut persons = Persons::default();
    let mut end: Option<Instant> = None;
    let code = loop {
        let wait = match end {
            Some(end) => end.saturating_duration_since(Instant::now()),
            None => LOOK,
        };
        match events.recv_timeout(wait) {
            Ok(Event::Ended(code)) => break code,
            Ok(Event::Told) => {
                let _ = kill_process(window, Signal::TERM);
                end = end.or_else(|| Some(Instant::now() + GRACE));
            }
            Err(RecvTimeoutError::Timeout) if end.is_some() => {
                let _ = kill_process(window, Signal::KILL);
                end = Some(Instant::now() + LOOK);
            }
            Err(RecvTimeoutError::Timeout) => persons.look(&mark),
            Err(RecvTimeoutError::Disconnected) => break 1,
        }
    };
    for _ in 0..ROUNDS {
        persons.look(&mark);
        let mut left = processes::started_by_keeper(own, &mark);
        left.retain(|process| !persons.have(process));
        if left.is_empty() {
            break;
        }
        processes::end(&left);
    }
    Ok(code)
}

/// Takes the exit of every child, those it was given too, and tells of the window's.
fn reap(window: Pid, send: &Sender<Event>) {
    loop {
        match wait(WaitOptions::empty()) {
            Ok(Some((id, status))) if id == window => {
                let status = std::process::ExitStatus::from_raw(status.as_raw());
                let code = status.code().or(status.signal().map(|signal| 128 + signal));
                let _ = send.send(Event::Ended(code.unwrap_or(1)));
            }
            Ok(_) | Err(rustix::io::Errno::INTR) => {}
            // No child is left.
            Err(_) => return,
        }
    }
}

/// What was seen in the core's terminals, by number and start.
#[derive(Default)]
struct Persons(BTreeSet<(i32, String)>);

impl Persons {
    fn look(&mut self, mark: &str) {
        let now = processes::of_the_core(mark);
        self.0
            .extend(now.into_iter().map(|one| (one.id, one.started)));
    }

    fn have(&self, process: &Process) -> bool {
        self.0.contains(&(process.id, process.started.clone()))
    }
}
