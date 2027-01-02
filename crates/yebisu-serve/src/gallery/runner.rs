//! Running one step of an entry: as the person, in the entry's own folder, with a time
//! limit and a log. `HOME` leads to a folder of the entry, so what a step installs for
//! the user lies there. It finds the programs that a shell of the person finds, Herdr's
//! too. On Linux nothing below it can get more rights than it has; on
//! macOS stand-ins for `sudo` and its like only come first in the `PATH`.

use std::{
    ffi::OsString,
    fs::{self, File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    os::unix::{
        fs::PermissionsExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rustix::{
    fs::statvfs,
    process::{Pid, Signal, kill_process, kill_process_group},
};
use yebisu_gallery::{shorten, tools::Programs};

use super::made::HERDRS;

use crate::{
    Result,
    processes::{self, MARK, Process},
};

const LOOK: Duration = Duration::from_millis(50);
/// How often the person hears what a step says.
const TELL: Duration = Duration::from_secs(5);
/// A step that says more than this says nothing any more.
const MOST_LOG: u64 = 50 << 20;
/// What has to stay free on the disk.
const MOST_FULL: u64 = 1 << 30;
/// How long whoever ends a step waits until nothing of it runs.
const END_TIME: Duration = Duration::from_secs(10);
/// The end of what a failed step said.
const SAID_LINES: usize = 15;

/// Settings of the network and the language that a step may take over.
const TAKEN: [&str; 24] = [
    "ALL_PROXY",
    "CARGO_HTTP_CAINFO",
    "CURL_CA_BUNDLE",
    "GIT_SSL_CAINFO",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "LC_ALL",
    "LC_CTYPE",
    "LOGNAME",
    "NODE_EXTRA_CA_CERTS",
    "NO_PROXY",
    "PIP_CERT",
    "REQUESTS_CA_BUNDLE",
    "SHELL",
    "SSH_AUTH_SOCK",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "TMPDIR",
    "USER",
    "all_proxy",
    "http_proxy",
    "https_proxy",
    "no_proxy",
];

/// Where version managers keep their tools, which the programs on PATH ask `HOME` for,
/// and the login of GitHub's program.
const KEPT: [(&str, &str); 10] = [
    ("ASDF_DATA_DIR", ".asdf"),
    ("FNM_DIR", ".local/share/fnm"),
    ("GH_CONFIG_DIR", ".config/gh"),
    ("MISE_DATA_DIR", ".local/share/mise"),
    ("NVM_DIR", ".nvm"),
    ("PYENV_ROOT", ".pyenv"),
    ("RBENV_ROOT", ".rbenv"),
    ("RUSTUP_HOME", ".rustup"),
    ("SDKMAN_DIR", ".sdkman"),
    ("VOLTA_HOME", ".volta"),
];

/// Programs that give the rights of an administrator.
const ADMINISTRATORS: [&str; 7] = [
    "doas", "pkexec", "run0", "su", "sudo", "sudoedit", "sudo-rs",
];

static STEPS: AtomicU64 = AtomicU64::new(0);

/// The step that runs now.
struct Running {
    key: String,
    /// Somebody wants it to end.
    is_ended: bool,
}

/// Runs one step at a time.
pub struct Runner {
    /// The person's.
    home: PathBuf,
    /// Where the person's programs are, and after them Herdr's.
    path: OsString,
    /// The program that keeps the processes of a step together, where that is possible.
    keeper: Option<PathBuf>,
    running: Mutex<Option<Running>>,
}

/// What to run.
pub struct Job<'a> {
    pub script: &'a str,
    pub folder: &'a Path,
    /// The entry's own home folder.
    pub home: &'a Path,
    pub app: &'a Path,
    pub log: &'a Path,
    pub time: Duration,
    /// For a program that refuses what it must not do here.
    pub never: &'a Path,
}

impl Runner {
    pub fn new(home: PathBuf, path: OsString, keeper: Option<PathBuf>) -> Self {
        Self {
            home,
            path,
            keeper,
            running: Mutex::default(),
        }
    }

    fn running(&self) -> std::sync::MutexGuard<'_, Option<Running>> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ends the step that runs for this entry, or for any. Returns at once; nothing of
    /// it is used.
    pub fn end(&self, key: Option<&str>) {
        if let Some(running) = &mut *self.running()
            && key.is_none_or(|key| key == running.key)
        {
            running.is_ended = true;
        }
    }

    /// Ends the steps of this entry, or of all, and decides that no others begin. One
    /// that begins in this moment either sees the decision or is ended after it. When
    /// this returns, nothing of them runs, unless that takes very long.
    pub fn end_around<T>(&self, key: Option<&str>, decide: impl FnOnce() -> T) -> T {
        self.end(key);
        let decided = decide();
        self.end(key);
        let start = Instant::now();
        let is_running = || {
            let running = self.running();
            running.as_ref().is_some_and(|running| running.is_ended)
        };
        while is_running() && start.elapsed() < END_TIME {
            thread::sleep(LOOK / 5);
        }
        decided
    }

    /// Takes note whose steps run from now on, until [`rest`](Self::rest).
    pub fn begin(&self, key: &str) {
        *self.running() = Some(Running {
            key: key.to_owned(),
            is_ended: false,
        });
    }

    pub fn rest(&self) {
        *self.running() = None;
    }

    pub fn is_ended(&self) -> bool {
        self.running()
            .as_ref()
            .is_some_and(|running| running.is_ended)
    }

    fn environment(&self, job: &Job<'_>, mark: &str) -> Vec<(OsString, OsString)> {
        let taken = TAKEN
            .iter()
            .filter_map(|name| Some((*name, std::env::var_os(name)?)));
        let kept = KEPT.iter().filter_map(|(name, path)| {
            let usual = self.home.join(path);
            let set = std::env::var_os(name).map(PathBuf::from);
            Some((
                *name,
                set.or(Some(usual)).filter(|path| path.is_dir())?.into(),
            ))
        });
        let home = job.home;
        let local = home.join(".local");
        let bin = local.join("bin");
        let mut path = OsString::from(job.never);
        for part in [
            bin.as_os_str(),
            home.join(".cargo/bin").as_os_str(),
            self.path.as_os_str(),
        ] {
            path.push(":");
            path.push(part);
        }
        let own: [(&str, OsString); 21] = [
            ("BIN_DIR", bin.clone().into()),
            ("BUN_INSTALL_BIN", bin.clone().into()),
            ("BUN_INSTALL_GLOBAL_DIR", local.join("share/bun").into()),
            ("CARGO_INSTALL_ROOT", local.clone().into()),
            ("CI", "1".into()),
            ("DENO_INSTALL_ROOT", local.clone().into()),
            ("DO_NOT_TRACK", "1".into()),
            ("GIT_TERMINAL_PROMPT", "0".into()),
            ("GOBIN", bin.clone().into()),
            ("HERDR_APP_HOME", job.app.into()),
            ("HERDR_APP_NO_UPDATE", "1".into()),
            ("HERDR_TELEMETRY", "0".into()),
            ("HOME", home.into()),
            ("INSTALL_DIR", bin.clone().into()),
            ("NO_COLOR", "1".into()),
            ("PATH", path),
            ("PIP_DISABLE_PIP_VERSION_CHECK", "1".into()),
            ("PYTHONPATH", home.join("python").into()),
            ("TERM", "dumb".into()),
            (MARK, mark.into()),
            ("npm_config_prefix", local.clone().into()),
        ];
        let all = taken.chain(kept).chain(own);
        all.map(|(name, value)| (name.into(), value)).collect()
    }

    fn spawn(&self, job: &Job<'_>, mark: &str, log: &File) -> Result<Child> {
        let mut command = match &self.keeper {
            #[cfg(target_os = "linux")]
            Some(keeper) => {
                let mut command = Command::new(keeper);
                command.arg(crate::keeper::STEP).arg("bash");
                command
            }
            _ => Command::new("bash"),
        };
        command
            .args(["-c", job.script])
            .env_clear()
            .envs(self.environment(job, mark))
            .current_dir(job.folder)
            .stdin(Stdio::null())
            .stdout(log.try_clone()?)
            .stderr(log.try_clone()?)
            .process_group(0);
        Ok(command.spawn()?)
    }

    /// Runs it to its end. An error tells why it failed, in words for the person.
    pub fn run(&self, job: &Job<'_>, say: &dyn Fn(&str)) -> std::result::Result<(), String> {
        let failed = |error: &dyn std::fmt::Display| error.to_string();
        refuse_administrators(job.never).map_err(|error| failed(&error))?;
        let bin = job.home.join(".local/bin");
        bring_herdr(&bin, &Programs::new(&self.path)).map_err(|error| failed(&error))?;
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(job.log)
            .map_err(|error| failed(&error))?;
        let shown = job.folder.display();
        let head = format!("\n== in {shown}\n{}\n--\n", job.script);
        let _ = log.write_all(head.as_bytes());
        let start = log.metadata().map_or(0, |about| about.len());
        let count = STEPS.fetch_add(1, Ordering::Relaxed);
        let mark = format!("step-{}-{count}", std::process::id());
        let child = self.spawn(job, &mark, &log);
        let mut child = child.map_err(|error| failed(&error))?;
        let id = i32::try_from(child.id()).unwrap_or_default();
        // Without a keeper what leaves the group is only known while its parent runs.
        let mut below = Vec::new();
        let look = |below: &mut Vec<Process>| {
            if self.keeper.is_none() {
                below.extend(processes::all_below(id));
            }
        };
        let begun = Instant::now();
        let mut told = begun;
        let ended = loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => break Ok(()),
                Ok(Some(status)) => break Err(format!("It failed ({status}).")),
                Ok(None) => {}
                Err(error) => break Err(failed(&error)),
            }
            if self.is_ended() {
                break Err("It was stopped.".to_owned());
            }
            if begun.elapsed() > job.time {
                let minutes = job.time.as_secs().div_ceil(60);
                break Err(format!("It took longer than {minutes} minutes."));
            }
            if told.elapsed() > TELL {
                told = Instant::now();
                look(&mut below);
                if let Some(line) = last_lines(job.log, start, 1).pop() {
                    say(&shorten(&line, 200));
                }
                if log.metadata().is_ok_and(|about| about.len() > MOST_LOG) {
                    break Err("It says too much.".to_owned());
                }
                let free = statvfs(job.home).map(|disk| disk.f_bavail * disk.f_frsize);
                if free.is_ok_and(|free| free < MOST_FULL) {
                    break Err("The disk is almost full.".to_owned());
                }
            }
            thread::sleep(LOOK);
        };
        if matches!(child.try_wait(), Ok(None)) {
            look(&mut below);
            self.kill(&mut child);
        }
        // A keeper ends with a code. If a signal ended it, which a step can send, it took
        // nothing with it, and what was below it is known by its group and its mark.
        let was_forced = child.wait().is_ok_and(|status| status.signal().is_some());
        if self.keeper.is_none() || was_forced {
            processes::end_group(id, LOOK * 4);
            processes::end(&below);
            processes::end_found(|| processes::marked(&mark));
        }
        ended.map_err(|why: String| {
            let said = last_lines(job.log, start, SAID_LINES).join("\n");
            if said.contains("snap-confine") {
                // Its programs are started with more rights than a step can get.
                format!("{why} Programs from snap cannot run here. It said at last:\n{said}")
            } else if said.is_empty() {
                why
            } else {
                format!("{why} It said at last:\n{said}")
            }
        })
    }

    /// A keeper ends everything below it when it is told to end.
    fn kill(&self, child: &mut Child) {
        let id = i32::try_from(child.id()).ok().and_then(Pid::from_raw);
        let Some(id) = id else {
            return;
        };
        let patience = if self.keeper.is_some() {
            let _ = kill_process(id, Signal::TERM);
            Duration::from_secs(8)
        } else {
            let _ = kill_process_group(id, Signal::TERM);
            Duration::from_secs(1)
        };
        let start = Instant::now();
        while start.elapsed() < patience {
            if !matches!(child.try_wait(), Ok(None)) {
                return;
            }
            thread::sleep(LOOK);
        }
        let _ = kill_process_group(id, Signal::KILL);
        let _ = child.wait();
    }
}

/// Herdr is installed into `~/.local/bin`, so scripts look for it there. What is on the
/// `PATH` gets a small script of its name in the folder of the entry. No link: who writes
/// over one would write into the person's program.
fn bring_herdr(bin: &Path, here: &Programs) -> Result<()> {
    for name in HERDRS {
        let to = bin.join(name);
        // A step may have brought one.
        if to.symlink_metadata().is_ok() {
            continue;
        }
        let Some(program) = here.find(name) else {
            continue;
        };
        let program = program.to_string_lossy().replace('\'', "'\\''");
        yebisu_gallery::write(
            &to,
            format!("#!/bin/sh\nexec '{program}' \"$@\"\n").as_bytes(),
        )?;
        fs::set_permissions(&to, fs::Permissions::from_mode(0o755))?;
    }
    Ok(())
}

/// Programs in front of all others that only say no.
fn refuse_administrators(folder: &Path) -> Result<()> {
    fs::create_dir_all(folder)?;
    for name in ADMINISTRATORS {
        let path = folder.join(name);
        if !path.exists() {
            let text = "#!/bin/sh\necho \"yebisu: no step of an entry gets the rights of an administrator\" >&2\nexit 1\n";
            fs::write(&path, text)?;
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        }
    }
    Ok(())
}

/// The last lines of a log after a place in it, without the codes for a terminal.
fn last_lines(log: &Path, start: u64, count: usize) -> Vec<String> {
    const MOST: u64 = 16 << 10;
    let read = || -> std::io::Result<Vec<u8>> {
        let mut file = File::open(log)?;
        let length = file.metadata()?.len();
        file.seek(SeekFrom::Start(start.max(length.saturating_sub(MOST))))?;
        let mut bytes = Vec::new();
        file.take(MOST).read_to_end(&mut bytes)?;
        Ok(bytes)
    };
    let text = String::from_utf8_lossy(&read().unwrap_or_default()).into_owned();
    let plain = without_codes(&text);
    let lines = plain.split(['\n', '\r']).map(str::trim_end);
    let mut lines: Vec<String> = lines
        .filter(|line| !line.trim().is_empty())
        .map(str::to_owned)
        .collect();
    lines.split_off(lines.len().saturating_sub(count))
}

fn without_codes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\u{1b}' {
            out.push(c);
            continue;
        }
        if chars.next() == Some('[') {
            for c in chars.by_ref() {
                if c.is_ascii_alphabetic() {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
