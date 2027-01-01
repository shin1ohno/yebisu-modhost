//! Running the few programs this crate needs, curl and git, with nothing of the
//! person's own settings and within limits.

use std::{
    ffi::OsStr,
    io::Read,
    os::unix::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::{Error, Result, memory};

/// How often a running program is looked at.
const LOOK: Duration = Duration::from_millis(50);
/// The same for its memory, which takes longer.
const LOOK_AT_MEMORY: Duration = Duration::from_millis(400);
/// Of a program with its helpers. The largest repository of the gallery needs less
/// than a third.
const MOST_MEMORY: u64 = 2 << 30;
const MOST_COMPLAINT: usize = 4 << 10;

/// Settings of the network that a program may take over.
const NETWORK: [&str; 16] = [
    "ALL_PROXY",
    "CURL_CA_BUNDLE",
    "GIT_SSL_CAINFO",
    "GIT_SSL_CAPATH",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "NO_PROXY",
    "PATH",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "TMPDIR",
    "all_proxy",
    "http_proxy",
    "https_proxy",
    "no_proxy",
];

pub struct Program<'a> {
    command: Command,
    name: &'static str,
    limit: Duration,
    /// Looked at while it runs; an error stops it.
    watch: Option<&'a dyn Fn() -> Result<()>>,
    /// Lines it printed so far.
    lines: Arc<AtomicUsize>,
    most_memory: u64,
}

impl<'a> Program<'a> {
    pub fn new(name: &'static str, limit: Duration) -> Self {
        let mut command = Command::new(name);
        command.env_clear().stdin(Stdio::null());
        for key in NETWORK {
            if let Some(value) = std::env::var_os(key) {
                command.env(key, value);
            }
        }
        // In a group of its own, so that its helpers end with it.
        command.process_group(0);
        Self {
            command,
            name,
            limit,
            watch: None,
            lines: Arc::default(),
            most_memory: MOST_MEMORY,
        }
    }

    pub fn args(mut self, args: impl IntoIterator<Item = impl AsRef<OsStr>>) -> Self {
        self.command.args(args);
        self
    }

    pub fn env(mut self, key: &str, value: &str) -> Self {
        self.command.env(key, value);
        self
    }

    pub fn folder(mut self, folder: &Path) -> Self {
        self.command.current_dir(folder);
        self
    }

    pub fn watch(mut self, watch: &'a dyn Fn() -> Result<()>) -> Self {
        self.watch = Some(watch);
        self
    }

    /// Counts the lines it prints while it runs, for a `watch`.
    pub fn count(mut self, lines: &Arc<AtomicUsize>) -> Self {
        self.lines = lines.clone();
        self
    }

    /// Runs it to its end and returns what it printed.
    pub fn run(mut self) -> Result<String> {
        let name = self.name;
        let failed = |why: String| Error::Program { name, why };
        self.command.stdout(Stdio::piped()).stderr(Stdio::piped());
        let mut child = self.command.spawn().map_err(|error| {
            failed(match error.kind() {
                std::io::ErrorKind::NotFound => "is not installed on this host".to_owned(),
                _ => error.to_string(),
            })
        })?;
        let group = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
        let lines = self.lines.clone();
        let said = child.stdout.take().map(|out| reader(out, lines));
        let complained = child.stderr.take().map(|out| reader(out, Arc::default()));
        let start = Instant::now();
        let mut weighed = start;
        let ended = loop {
            if let Some(status) = child.try_wait()? {
                break Ok(status);
            }
            let watched = self.watch.map_or(Ok(()), |watch| watch());
            if let Err(error) = watched {
                break Err(error);
            }
            if start.elapsed() > self.limit {
                let seconds = self.limit.as_secs();
                break Err(failed(format!("took longer than {seconds} seconds")));
            }
            if weighed.elapsed() > LOOK_AT_MEMORY {
                weighed = Instant::now();
                if group.is_some_and(|group| memory::of_group(group) > self.most_memory) {
                    break Err(failed("needs too much memory".to_owned()));
                }
            }
            thread::sleep(LOOK);
        };
        if ended.is_err() {
            if let Some(group) = group {
                let _ = kill_process_group(group, Signal::KILL);
            }
            child.wait()?;
        }
        let text = |thread: Option<thread::JoinHandle<String>>| {
            thread
                .and_then(|thread| thread.join().ok())
                .unwrap_or_default()
        };
        let (said, complained) = (text(said), text(complained));
        if ended?.success() {
            return Ok(said);
        }
        Err(failed(reason(&complained)))
    }
}

/// What went wrong, out of everything a program complained about: git explains
/// its reason in more lines after it.
fn reason(complaint: &str) -> String {
    let mut lines = complaint.lines().map(str::trim);
    let is_reason = |line: &&str| {
        ["fatal:", "error:", "curl:"]
            .iter()
            .any(|start| line.starts_with(start))
    };
    let first = lines.clone().find(is_reason);
    let last = || lines.rfind(|line| !line.is_empty());
    first.or_else(last).unwrap_or("failed").to_owned()
}

/// Reads everything, so that the program never waits, and keeps the start.
fn reader(
    from: impl Read + Send + 'static,
    lines: Arc<AtomicUsize>,
) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut from = from;
        let mut start = Vec::new();
        let mut some = [0; 16 << 10];
        loop {
            let count = match from.read(&mut some) {
                Ok(0) => break,
                Ok(count) => count,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => break,
            };
            let some = some.get(..count).unwrap_or_default();
            let ends = some.iter().filter(|byte| **byte == b'\n').count();
            lines.fetch_add(ends, Ordering::Relaxed);
            let left = MOST_COMPLAINT.saturating_sub(start.len());
            start.extend_from_slice(some.get(..left.min(count)).unwrap_or_default());
        }
        String::from_utf8_lossy(&start).into_owned()
    })
}

#[cfg(test)]
#[path = "program_tests.rs"]
mod tests;
