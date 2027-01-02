//! The person's own PATH. A service and a command over SSH start with a short
//! one, and mods run what the person has.

use std::{
    env,
    ffi::{OsStr, OsString},
    io::Read,
    os::unix::process::CommandExt,
    path::PathBuf,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::Duration,
};

/// A slow profile must not hold up the windows.
const PATIENCE: Duration = Duration::from_secs(5);
const FRAME: (&str, &str) = ("yebisu-path[", "]yebisu-path");

/// The PATH of the login shell, then this program's own, then the usual places.
pub fn path(home: &std::path::Path) -> OsString {
    let own = env::var_os("PATH").unwrap_or_default();
    let login = ask(&env::var_os("SHELL").unwrap_or_else(|| "/bin/sh".into()));
    let usual = [".local/bin", ".cargo/bin"].map(|folder| home.join(folder));
    let system = ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"].map(PathBuf::from);
    join(
        &[login.unwrap_or_default(), own],
        usual.into_iter().chain(system),
    )
}

fn join(paths: &[OsString], usual: impl Iterator<Item = PathBuf>) -> OsString {
    let mut folders: Vec<PathBuf> = Vec::new();
    let all = paths.iter().flat_map(|path| env::split_paths(path));
    for folder in all.chain(usual) {
        // An empty or relative one means another folder for each program.
        if folder.is_absolute() && !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    env::join_paths(folders).unwrap_or_default()
}

fn ask(shell: &OsStr) -> Option<OsString> {
    let print = format!("printf '{}%s{}' \"$PATH\"", FRAME.0, FRAME.1);
    let mut child = Command::new(shell)
        .args(["-lc", &print])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (send, answer) = mpsc::channel();
    thread::spawn(move || {
        let mut said = String::new();
        let _ = out.by_ref().take(1 << 20).read_to_string(&mut said);
        let _ = send.send(said);
    });
    let said = answer.recv_timeout(PATIENCE).ok();
    let _ = child.kill();
    let _ = child.wait();
    framed(&said?)
}

/// A chatty profile prints around the answer, and a shell that is no shell of
/// this kind prints something else.
fn framed(said: &str) -> Option<OsString> {
    let (_, rest) = said.split_once(FRAME.0)?;
    let (path, _) = rest.rsplit_once(FRAME.1)?;
    (!path.is_empty() && path != "$PATH").then(|| path.into())
}

#[cfg(test)]
#[path = "shell_tests.rs"]
mod tests;
