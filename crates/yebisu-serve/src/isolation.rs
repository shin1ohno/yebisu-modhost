//! Where untried code runs: without the person's files, without a network, and
//! with an end. It sees Herdr, the system's programs and one folder that is thrown
//! away.

use std::{
    ffi::{OsStr, OsString},
    io::Read,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process_group};
use yebisu_gallery::{shorten, tools::Programs};

use crate::{Result, places::Places};

const TIME: Duration = Duration::from_secs(60);
const MOST_BYTES: u64 = 64 << 10;

/// What a program needs to run, and nothing of a person.
const SYSTEM: [&str; 14] = [
    "/bin",
    "/etc/alternatives",
    "/etc/fonts",
    "/etc/ld.so.cache",
    "/etc/ld.so.conf",
    "/etc/ld.so.conf.d",
    "/etc/nsswitch.conf",
    "/etc/passwd",
    "/lib",
    "/lib64",
    "/nix/store",
    "/run/current-system",
    "/sbin",
    "/usr",
];

/// The folder's name inside.
const INSIDE: &str = "/home/try";
const PARTS: &str = "/opt/yebisu";

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Isolation {
    /// bubblewrap: namespaces of its own for everything, the network included.
    Bubblewrap,
    /// A program of the person: `program folder command argument ...` has to run
    /// the command so that it reaches nothing but the folder.
    Named(PathBuf),
}

impl Isolation {
    /// The one this host has, if it works: some systems forbid namespaces.
    pub fn find(path: &OsStr) -> Option<Self> {
        let here = cfg!(target_os = "linux") && Programs::new(path).has("bwrap");
        let works = here && {
            let args = ["--unshare-all", "--ro-bind", "/", "/", "true"];
            let mut command = Command::new("bwrap");
            command.args(args).stdin(Stdio::null());
            command.stdout(Stdio::null()).stderr(Stdio::null());
            command.status().is_ok_and(|status| status.success())
        };
        works.then_some(Self::Bubblewrap)
    }

    /// The command that runs Herdr's own check of one mod, isolated.
    fn command(&self, places: &Places, folder: &Path, target: &Path) -> Command {
        let variables = |home: &Path, app: &Path| -> Vec<(&'static str, OsString)> {
            vec![
                ("HOME", home.into()),
                ("PATH", "/usr/local/bin:/usr/bin:/bin".into()),
                ("LANG", "C.UTF-8".into()),
                ("HERDR_APP_HOME", app.into()),
                ("HERDR_APP_NO_UPDATE", "1".into()),
                ("HERDR_APP_NO_SOUND", "1".into()),
                ("HERDR_TELEMETRY", "0".into()),
                ("DO_NOT_TRACK", "1".into()),
                // Otherwise it hands itself to launchd, away from the isolation.
                ("HERDR_CHECK_DIRECT", std::process::id().to_string().into()),
            ]
        };
        // <folder>/.config/yebisu/herdr-app/mods/<name>
        let app = target.ancestors().nth(2).unwrap_or(folder);
        let below = |path: &Path| {
            let path = path.strip_prefix(folder).unwrap_or(path);
            Path::new(INSIDE).join(path)
        };
        match self {
            Self::Named(program) => {
                let mut command = Command::new(program);
                command.env_clear().envs(variables(folder, app));
                command.arg(folder).arg(places.window());
                command.arg("check").arg(target);
                command
            }
            Self::Bubblewrap => {
                let mut command = Command::new("bwrap");
                command
                    .env_clear()
                    .env("PATH", "/usr/local/bin:/usr/bin:/bin");
                command.args([
                    "--unshare-all",
                    "--die-with-parent",
                    "--new-session",
                    "--clearenv",
                ]);
                for path in SYSTEM {
                    command.args(["--ro-bind-try", path, path]);
                }
                command.args(["--proc", "/proc", "--dev", "/dev", "--tmpfs", "/tmp"]);
                command.arg("--ro-bind").arg(&places.parts).arg(PARTS);
                command.arg("--bind").arg(folder).arg(INSIDE);
                command.args(["--chdir", INSIDE]);
                for (name, value) in variables(Path::new(INSIDE), &below(app)) {
                    command.arg("--setenv").arg(name).arg(value);
                }
                let window = places.window();
                let window = window.strip_prefix(&places.parts).unwrap_or(&window);
                command.arg("--").arg(Path::new(PARTS).join(window));
                command.arg("check").arg(below(target));
                command
            }
        }
    }

    /// Whether Herdr can load the mod; the reason if not.
    pub fn check(
        &self,
        places: &Places,
        folder: &Path,
        target: &Path,
    ) -> Result<std::result::Result<(), String>> {
        let mut command = self.command(places, folder, target);
        let mut child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()?;
        let readers = [
            child.stdout.take().map(reader),
            child.stderr.take().map(reader),
        ];
        let start = Instant::now();
        let status = loop {
            if let Some(status) = child.try_wait()? {
                break Some(status);
            }
            if start.elapsed() > TIME {
                break None;
            }
            thread::sleep(Duration::from_millis(30));
        };
        // Whatever it left behind goes too.
        if let Some(group) = i32::try_from(child.id()).ok().and_then(Pid::from_raw) {
            let _ = kill_process_group(group, Signal::KILL);
        }
        child.wait()?;
        let said: Vec<String> = readers
            .into_iter()
            .flatten()
            .filter_map(|reader| reader.join().ok())
            .collect();
        Ok(match status {
            Some(status) if status.success() => Ok(()),
            Some(_) => Err(reason(&said.join("\n"))),
            None => Err("it did not load in time".to_owned()),
        })
    }
}

fn reader(from: impl Read + Send + 'static) -> thread::JoinHandle<String> {
    thread::spawn(move || {
        let mut start = Vec::new();
        let mut from = from;
        let _ = from.by_ref().take(MOST_BYTES).read_to_end(&mut start);
        let _ = std::io::copy(&mut from, &mut std::io::sink());
        String::from_utf8_lossy(&start).into_owned()
    })
}

/// The first line that says something, without the log's.
fn reason(said: &str) -> String {
    let is_log = |line: &str| {
        let first = line.split_whitespace().next().unwrap_or_default();
        ["DEBUG", "INFO", "TRACE", "WARN"].contains(&first)
    };
    let line = said
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !is_log(line));
    shorten(line.unwrap_or("it did not load"), 300)
}

#[cfg(test)]
#[path = "isolation_tests.rs"]
mod tests;
