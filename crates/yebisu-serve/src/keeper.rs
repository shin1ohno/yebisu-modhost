//! A small program between the resident one and the window. On Linux a process
//! that loses its parent goes to the nearest one above it that asked for such, so
//! with this one in between nothing of a mod leaves the tree by detaching itself,
//! whatever it does to its group, its session and its variables. Other systems
//! have nothing like it.
//!
//! It starts the window, and when that ends, it ends everything else that is left
//! but the core and what runs in its terminals. Only then it ends itself. It does the
//! same for a step of an entry. That has no terminal, so nothing of it is left.

use std::{
    collections::BTreeSet,
    os::unix::process::ExitStatusExt,
    process::Command,
    sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel},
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
    processes::{self, Process},
};

/// The command's name; only the resident program uses it.
pub const COMMAND: &str = "keep-window";
/// The same for a step.
pub const STEP: &str = "keep-step";
/// How often it looks what runs in the terminals. One of these that leaves the tree
/// later still counts as the person's.
const LOOK: Duration = Duration::from_secs(5);
/// How long the window has after it was told to end.
const GRACE: Duration = Duration::from_millis(1500);
/// How long it ends what is left. Whoever told it to end waits for a little longer.
const ENDING: Duration = Duration::from_secs(4);
/// How long what is left has to end by itself.
const PATIENCE: Duration = Duration::from_millis(500);

/// How long it ends only what becomes its child.
const BURST: Duration = Duration::from_millis(300);

/// So many of these have to find nothing before nothing is left.
const LOOKS: usize = 40;

/// What of these is to be ended?
enum Look {
    Everything,
    Children(Vec<Process>),
}

enum Event {
    /// With the code that a shell would tell.
    Ended(i32),
    Told,
}

/// Runs the window to its end.
pub fn keep(program: &str, args: &[&str]) -> Result<i32> {
    let (window, events) = start(program, args)?;
    let own = getpid().as_raw_nonzero().get();
    let id = window.as_raw_nonzero().get();
    let mut seen = Seen::default();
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
            Err(RecvTimeoutError::Timeout) => drop(seen.look(own, id)),
            Err(RecvTimeoutError::Disconnected) => break 1,
        }
    };
    end_all(&mut |look| match look {
        Look::Everything => seen.look(own, id),
        Look::Children(mut all) => {
            all.retain(|one| !one.is_core && !seen.is_persons(one));
            all
        }
    });
    Ok(code)
}

/// Runs a step to its end, or until this is told to end.
pub fn step(program: &str, args: &[&str]) -> Result<i32> {
    // From here on no program gets more rights than it is started with, whatever its
    // file says: none of `sudo`, by whichever path, none of its like.
    rustix::thread::set_no_new_privs(true).map_err(std::io::Error::from)?;
    let (_, events) = start(program, args)?;
    let code = match events.recv() {
        Ok(Event::Ended(code)) => code,
        Ok(Event::Told) => 128 + Signal::TERM.as_raw(),
        Err(_) => 1,
    };
    let own = getpid().as_raw_nonzero().get();
    end_all(&mut |look| match look {
        Look::Everything => processes::all_below(own),
        Look::Children(all) => all,
    });
    Ok(code)
}

/// Starts it, as the parent of everything that loses its own below this.
fn start(program: &str, args: &[&str]) -> Result<(Pid, Receiver<Event>)> {
    set_child_subreaper(Some(getpid())).map_err(std::io::Error::from)?;
    let (send, events) = channel();
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
    let told = send.clone();
    thread::spawn(move || {
        for _ in signals.forever() {
            let _ = told.send(Event::Told);
        }
    });
    let child = Command::new(program).args(args).spawn()?;
    let child = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
    let child = child.ok_or_else(|| Error::Program {
        program: program.to_owned(),
        why: "has no number".to_owned(),
    })?;
    thread::spawn(move || reap(child, &send));
    Ok((child, events))
}

/// Ends what is left. First it is asked to. What starts something new then is held
/// still, until a look finds nothing that is not, and ended by force.
///
/// A program that starts itself anew all the time is gone before a look at everything is
/// over. But it lands here each time, as a child of this program, where it is met.
fn end_all(left: &mut dyn FnMut(Look) -> Vec<Process>) {
    processes::tell(&left(Look::Everything), Signal::TERM, PATIENCE);
    let end = Instant::now() + ENDING;
    while Instant::now() < end {
        let burst = Instant::now() + BURST;
        loop {
            let children = left(Look::Children(processes::children()));
            if children.is_empty() || Instant::now() > burst {
                break;
            }
            for id in children.iter().filter_map(|one| Pid::from_raw(one.id)) {
                let _ = kill_process(id, Signal::KILL);
            }
        }
        let mut held: Vec<Process> = Vec::new();
        loop {
            let mut new = left(Look::Everything);
            new.retain(|process| !held.contains(process));
            if new.is_empty() {
                break;
            }
            processes::tell(&new, Signal::STOP, Duration::ZERO);
            held.append(&mut new);
            if Instant::now() > end {
                break;
            }
        }
        if held.is_empty() {
            // One that is between two of its lives is in no single look.
            let is_left = (0..LOOKS).any(|_| {
                thread::sleep(Duration::from_micros(50));
                !left(Look::Children(processes::children())).is_empty()
            });
            if !is_left {
                return;
            }
        }
        processes::tell(&held, Signal::KILL, PATIENCE);
    }
    eprintln!("yebisu: something that it started could not be ended");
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

/// What was seen below the keeper, by number and start.
#[derive(Default)]
struct Seen {
    /// The core, and in its terminals.
    persons: BTreeSet<(i32, String)>,
    /// The names of those terminals.
    terminals: BTreeSet<String>,
    /// Below the window.
    mods: BTreeSet<(i32, String)>,
}

impl Seen {
    /// Returns what is not the person's.
    fn look(&mut self, keeper: i32, window: i32) -> Vec<Process> {
        let mut all = processes::all_below(keeper);
        let core = processes::of_the_core(&all);
        let below = processes::below_one(&all, window);
        let name = |one: &Process| (one.id, one.started.clone());
        for one in &all {
            if core.contains(&one.id) {
                self.persons.insert(name(one));
                self.terminals.extend(one.terminal.clone());
            } else if below.contains(&one.id) {
                self.mods.insert(name(one));
            }
        }
        all.retain(|one| !core.contains(&one.id) && !self.is_persons(one));
        all
    }

    /// Whether something that left the terminals came from there. One that forbids
    /// looking at its environment, as a keeper of keys does, cannot be told apart. It
    /// stays, unless it was seen below the window.
    fn is_persons(&self, process: &Process) -> bool {
        let name = (process.id, process.started.clone());
        if self.persons.contains(&name) || self.mods.contains(&name) {
            return self.persons.contains(&name);
        }
        let is_from = |name: &String| self.terminals.contains(name);
        let mut persons = self.persons.iter();
        !process.is_open
            || process.terminal.as_ref().is_some_and(is_from)
            || persons.any(|(id, _)| *id == process.session)
    }
}

#[cfg(test)]
#[path = "keeper_tests.rs"]
mod tests;
