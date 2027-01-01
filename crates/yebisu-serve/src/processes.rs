//! The programs that a window's mods started. Ending the window does not end
//! all of them: some run in a group of their own. Herdr's core is started by the
//! window too, but the terminals live in it, so it and what is below it stay, and
//! so does everything that was started in one of its terminals.

use std::collections::{BTreeMap, BTreeSet};

use rustix::process::{Pid, Signal, kill_process, test_kill_process};

/// One process, told apart from a later one with the same number by its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: i32,
    pub parent: i32,
    pub started: String,
    /// The core, one of its helpers, or something from a terminal.
    pub is_core: bool,
    /// It has the window's mark in its environment. Only Linux tells.
    pub is_marked: bool,
}

/// The variable that marks everything a window starts.
pub const MARK: &str = "YEBISU_WINDOW_ID";
/// Herdr's core sets it in every terminal, and what runs there inherits it.
#[cfg(target_os = "linux")]
const TERMINAL: &[u8] = b"HC_TERMINAL_ID=";

/// Everything below `window`, and what has its mark, without the core and what is
/// below the core. Without a window only what has the mark.
pub fn started_by(window: Option<i32>, mark: &str) -> Vec<Process> {
    if mark.is_empty() {
        return Vec::new();
    }
    select(window, all(mark))
}

/// The same for the keeper itself: everything below it but the core's.
#[cfg(target_os = "linux")]
pub fn started_by_keeper(keeper: i32, mark: &str) -> Vec<Process> {
    let all = all(mark);
    let ids = below(&all, vec![keeper]);
    let core = below(&all, chosen(&all, |process| process.is_core));
    all.into_iter()
        .filter(|process| ids.contains(&process.id) && !core.contains(&process.id))
        .filter(|process| is_window(process.id))
        .collect()
}

/// The core and everything below it or from one of its terminals.
#[cfg(target_os = "linux")]
pub fn of_the_core(mark: &str) -> Vec<Process> {
    let mut all = all(mark);
    let core = below(&all, chosen(&all, |process| process.is_core));
    all.retain(|process| core.contains(&process.id));
    all
}

/// A process that a window can be. Everything of the computer is below the
/// first one, so taking that for a window would mean everybody's programs.
fn is_window(id: i32) -> bool {
    let own = i32::try_from(std::process::id()).unwrap_or_default();
    id > 1 && id != own && Some(id) != parent()
}

fn parent() -> Option<i32> {
    rustix::process::getppid().map(|id| id.as_raw_nonzero().get())
}

fn chosen(all: &[Process], is: impl Fn(&Process) -> bool) -> Vec<i32> {
    let chosen = all.iter().filter(|process| is(process));
    chosen.map(|process| process.id).collect()
}

/// These and everything below them.
fn below(all: &[Process], top: Vec<i32>) -> BTreeSet<i32> {
    let mut children: BTreeMap<i32, Vec<i32>> = BTreeMap::new();
    for process in all {
        children.entry(process.parent).or_default().push(process.id);
    }
    let mut seen: BTreeSet<i32> = top.iter().copied().collect();
    let mut open = top;
    while let Some(id) = open.pop() {
        for child in children.get(&id).into_iter().flatten() {
            if seen.insert(*child) {
                open.push(*child);
            }
        }
    }
    seen
}

fn select(window: Option<i32>, all: Vec<Process>) -> Vec<Process> {
    let core = below(&all, chosen(&all, |process| process.is_core));
    let mut ours = below(&all, chosen(&all, |process| process.is_marked));
    let window = window.filter(|id| is_window(*id));
    ours.extend(window.map(|id| below(&all, vec![id])).unwrap_or_default());
    all.into_iter()
        .filter(|process| ours.contains(&process.id) && !core.contains(&process.id))
        .filter(|process| Some(process.id) != window && is_window(process.id))
        .collect()
}

/// Ends those that still run: first with TERM, a moment later with KILL.
pub fn end(processes: &[Process]) {
    for (signal, wait) in [(Signal::TERM, 500), (Signal::KILL, 0)] {
        let running: Vec<Pid> = processes.iter().filter_map(still_running).collect();
        if running.is_empty() {
            return;
        }
        for id in &running {
            let _ = kill_process(*id, signal);
        }
        for _ in 0..wait / 50 {
            if !running.iter().any(|id| test_kill_process(*id).is_ok()) {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

fn still_running(process: &Process) -> Option<Pid> {
    // Whatever went wrong before, never these.
    if !is_window(process.id) {
        return None;
    }
    let now = one(process.id, "")?;
    (now.started == process.started).then(|| Pid::from_raw(process.id))?
}

#[cfg(target_os = "linux")]
fn all(mark: &str) -> Vec<Process> {
    let ids = std::fs::read_dir("/proc").into_iter().flatten().flatten();
    ids.filter_map(|entry| one(entry.file_name().to_str()?.parse().ok()?, mark))
        .collect()
}

#[cfg(target_os = "linux")]
fn one(id: i32, mark: &str) -> Option<Process> {
    let read = |name: &str| std::fs::read(format!("/proc/{id}/{name}"));
    let about = String::from_utf8_lossy(&read("stat").ok()?).into_owned();
    // The name stands in brackets and may itself hold some.
    let (_, rest) = about.rsplit_once(')')?;
    let fields: Vec<&str> = rest.split_whitespace().collect();
    // A process that ended and was not waited for.
    if fields.first() == Some(&"Z") {
        return None;
    }
    let program = std::fs::read_link(format!("/proc/{id}/exe")).unwrap_or_default();
    let variables = read("environ").unwrap_or_default();
    let has = |is: &dyn Fn(&[u8]) -> bool| variables.split(|byte| *byte == 0).any(is);
    let wanted = format!("{MARK}={mark}");
    Some(Process {
        id,
        parent: fields.get(1)?.parse().ok()?,
        started: (*fields.get(19)?).to_owned(),
        is_core: is_core(&program.to_string_lossy())
            || has(&|variable| variable.starts_with(TERMINAL)),
        is_marked: !mark.is_empty() && has(&|variable| variable == wanted.as_bytes()),
    })
}

#[cfg(not(target_os = "linux"))]
fn all(_mark: &str) -> Vec<Process> {
    list(&["-A"])
}

#[cfg(not(target_os = "linux"))]
fn one(id: i32, _mark: &str) -> Option<Process> {
    list(&["-p", &id.to_string()]).pop()
}

#[cfg(not(target_os = "linux"))]
fn list(which: &[&str]) -> Vec<Process> {
    // `comm` is the program with its folders and without arguments; `-ww` keeps
    // it whole where no terminal says how wide a line may be.
    let out = std::process::Command::new("ps")
        .arg("-ww")
        .args(which)
        .args(["-o", "pid=,ppid=,stat=,lstart=,comm="])
        .env("LC_ALL", "C")
        .output();
    let out = out.map(|out| out.stdout).unwrap_or_default();
    String::from_utf8_lossy(&out)
        .lines()
        .filter_map(read_line)
        .collect()
}

/// `pid ppid stat Thu Dec 25 09:30:00 2026 /folders/of the/program`
#[cfg(any(test, not(target_os = "linux")))]
fn read_line(line: &str) -> Option<Process> {
    let mut rest = line.trim();
    let mut word = || {
        let (word, after) = rest.split_once(char::is_whitespace)?;
        rest = after.trim_start();
        Some(word)
    };
    let (id, parent) = (word()?.parse().ok()?, word()?.parse().ok()?);
    if word()?.starts_with('Z') {
        return None;
    }
    let started = [word()?, word()?, word()?, word()?, word()?].join(" ");
    Some(Process {
        id,
        parent,
        started,
        // What is left may have spaces: macOS keeps the core in `Herdr Core.app`.
        is_core: is_core(rest),
        is_marked: false,
    })
}

fn is_core(program: &str) -> bool {
    let name = program.rsplit('/').next().unwrap_or_default();
    // A program that was replaced by an update.
    let name = name.split(' ').next().unwrap_or_default();
    ["herdr-core", "hc"].contains(&name)
}

#[cfg(test)]
#[path = "processes_tests.rs"]
mod tests;
