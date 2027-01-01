//! The programs that a window's mods started. Ending the window does not end
//! all of them: some run in a group of their own. Herdr's core is started by the
//! window too, but the terminals live in it, so it and what is below it stay, and
//! so does everything that was started in one of its terminals.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
    sync::{Mutex, PoisonError},
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process, kill_process_group, test_kill_process};

/// One process, told apart from a later one with the same number by its start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Process {
    pub id: i32,
    pub parent: i32,
    pub started: String,
    /// The one that leads its session. Only Linux tells, as it does what follows.
    pub session: i32,
    /// Where its program can be read.
    pub file: PathBuf,
    /// It is called like the core or one of its helpers. Only [`sure`] looks closer.
    pub is_core: bool,
    /// The terminal of the core that it says it is from.
    pub terminal: Option<String>,
    /// It has the window's mark in its environment.
    pub is_marked: bool,
    /// Its environment can be read. Some programs forbid that.
    pub is_open: bool,
}

/// The variable that marks everything that a window or a step starts.
pub const MARK: &str = "YEBISU_WINDOW_ID";
/// Herdr's core sets it in every terminal, and what runs there inherits it.
const TERMINAL: &str = "HC_TERMINAL_ID";

/// Everything below `window`, and what has its mark, without the core and what is
/// below the core. Without a window only what has the mark.
pub fn started_by(window: Option<i32>, mark: &str) -> Vec<Process> {
    if mark.is_empty() {
        return Vec::new();
    }
    let mut all = all(mark);
    let ours = ours(window, &all);
    sure(all.iter_mut().filter(|one| ours.contains(&one.id)));
    select(window, all)
}

/// Everything that has this mark, and everything below that, whatever it is.
pub fn marked(mark: &str) -> Vec<Process> {
    if mark.is_empty() {
        return Vec::new();
    }
    let mut all = all(mark);
    let ids = below(&all, chosen(&all, |process| process.is_marked));
    all.retain(|process| ids.contains(&process.id) && is_window(process.id));
    all
}

/// Looks into the programs of these, as far as they are called like the core.
fn sure<'a>(processes: impl Iterator<Item = &'a mut Process>) {
    for process in processes.filter(|process| process.is_core) {
        process.is_core = knows_terminals(&process.file);
    }
}

/// Everything below a process, whatever it is.
pub fn all_below(id: i32) -> Vec<Process> {
    let all = all("");
    let ids = below(&all, vec![id]);
    let mut all = all;
    all.retain(|process| process.id != id && ids.contains(&process.id) && is_window(process.id));
    sure(all.iter_mut());
    all
}

/// The children of this program. A look at them is over in no time.
#[cfg(target_os = "linux")]
pub fn children() -> Vec<Process> {
    let threads = std::fs::read_dir("/proc/self/task").into_iter().flatten();
    let lists = threads.flatten().filter_map(|thread| {
        let list = std::fs::read_to_string(thread.path().join("children"));
        list.ok()
    });
    let lists: Vec<String> = lists.collect();
    let ids = lists.iter().flat_map(|list| list.split_whitespace());
    let mut all: Vec<Process> = ids.filter_map(|id| one(id.parse().ok()?, "")).collect();
    sure(all.iter_mut());
    all
}

/// The numbers of the core and of everything below it.
#[cfg(target_os = "linux")]
pub fn of_the_core(all: &[Process]) -> BTreeSet<i32> {
    below(all, chosen(all, |process| process.is_core))
}

/// The numbers of these that are below one.
#[cfg(target_os = "linux")]
pub fn below_one(all: &[Process], id: i32) -> BTreeSet<i32> {
    below(all, vec![id])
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

/// Everything with the mark or below the window.
fn ours(window: Option<i32>, all: &[Process]) -> BTreeSet<i32> {
    let mut ours = below(all, chosen(all, |process| process.is_marked));
    let window = window.filter(|id| is_window(*id));
    ours.extend(window.map(|id| below(all, vec![id])).unwrap_or_default());
    ours
}

fn select(window: Option<i32>, all: Vec<Process>) -> Vec<Process> {
    let is_persons = |process: &Process| process.is_core || process.terminal.is_some();
    let core = below(&all, chosen(&all, is_persons));
    let ours = ours(window, &all);
    all.into_iter()
        .filter(|process| ours.contains(&process.id) && !core.contains(&process.id))
        .filter(|process| Some(process.id) != window && is_window(process.id))
        .collect()
}

/// Ends those that still run: first with TERM, a moment later with KILL.
pub fn end(processes: &[Process]) {
    tell(processes, Signal::TERM, Duration::from_millis(500));
    tell(processes, Signal::KILL, Duration::ZERO);
}

/// The same for what a look finds, until it finds nothing: one that is told to end can
/// start itself anew.
pub fn end_found(look: impl Fn() -> Vec<Process>) {
    /// So often at most. What forks faster than a look takes is not met by more.
    const LOOKS: usize = 20;
    end(&look());
    for _ in 0..LOOKS {
        let left = look();
        if left.is_empty() {
            return;
        }
        tell(&left, Signal::KILL, Duration::from_millis(100));
    }
}

/// Ends what is left of a group whose first process is over. The system gives its
/// number to nobody else as long as one of it runs.
pub fn end_group(id: i32, patience: Duration) {
    let Some(id) = Pid::from_raw(id).filter(|_| is_window(id)) else {
        return;
    };
    if kill_process_group(id, Signal::TERM).is_ok() {
        std::thread::sleep(patience);
        let _ = kill_process_group(id, Signal::KILL);
    }
}

/// Sends those that still run a signal, and waits at most so long until none does.
pub fn tell(processes: &[Process], signal: Signal, patience: Duration) {
    let running: Vec<Pid> = processes.iter().filter_map(still_running).collect();
    for id in &running {
        let _ = kill_process(*id, signal);
    }
    let start = Instant::now();
    let runs = |id: &Pid| test_kill_process(*id).is_ok();
    while start.elapsed() < patience && running.iter().any(runs) {
        std::thread::sleep(Duration::from_millis(5));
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
    let link = format!("/proc/{id}/exe");
    let program = std::fs::read_link(&link).unwrap_or_default();
    let environment = read("environ").ok();
    let variable = |name: &str| {
        let all = environment
            .iter()
            .flat_map(|all| all.split(|byte| *byte == 0));
        let mut values =
            all.filter_map(|one| one.strip_prefix(name.as_bytes())?.strip_prefix(b"="));
        values.next()
    };
    Some(Process {
        id,
        parent: fields.get(1)?.parse().ok()?,
        started: (*fields.get(19)?).to_owned(),
        session: fields.get(3)?.parse().ok()?,
        // The link leads to the program itself, also when its file is gone.
        file: PathBuf::from(&link),
        is_core: is_core(&program.to_string_lossy()),
        terminal: variable(TERMINAL).map(|value| String::from_utf8_lossy(value).into_owned()),
        is_marked: !mark.is_empty() && variable(MARK) == Some(mark.as_bytes()),
        is_open: environment.is_some(),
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
        file: PathBuf::from(rest),
        is_core: is_core(rest),
        session: 0,
        terminal: None,
        is_marked: false,
        is_open: true,
    })
}

/// Whether a program is called like the core.
fn is_core(program: &str) -> bool {
    let name = program.rsplit('/').next().unwrap_or_default();
    // A program that was replaced by an update.
    let name = name.split(' ').next().unwrap_or_default();
    ["herdr-core", "hc"].contains(&name)
}

/// The core sets the variable of its terminals, so its program has the name of that. One
/// that is only called like the core does not. What cannot be read gets the benefit of
/// the doubt: the person's terminals are in there.
fn knows_terminals(file: &Path) -> bool {
    use std::{io::Read, os::unix::fs::MetadataExt};
    type Known = BTreeMap<(u64, u64, u64, i64), bool>;
    static KNOWN: Mutex<Known> = Mutex::new(BTreeMap::new());
    let Ok(mut opened) = std::fs::File::open(file) else {
        return true;
    };
    let Ok(about) = opened.metadata() else {
        return true;
    };
    let id = (about.dev(), about.ino(), about.size(), about.mtime());
    let known = || KNOWN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(is_core) = known().get(&id) {
        return *is_core;
    }
    let mut bytes = Vec::new();
    if opened.read_to_end(&mut bytes).is_err() {
        return true;
    }
    let word = TERMINAL.as_bytes();
    let is_core = bytes.windows(word.len()).any(|part| part == word);
    known().insert(id, is_core);
    is_core
}

#[cfg(test)]
#[path = "processes_tests.rs"]
mod tests;
