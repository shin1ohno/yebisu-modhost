//! The program this one stands in front of.

use std::{
    ffi::OsString,
    io::{ErrorKind, Write},
    os::unix::{
        fs::PermissionsExt,
        process::{CommandExt, ExitStatusExt},
    },
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
};

use crate::{Error, Result};

/// Shims that passed the call on already. With two installations on `PATH` they
/// would otherwise call each other for ever.
const PASSED: &str = "YEBISU_SHIMS_PASSED";

/// The next program of this name on `PATH` that is none of `passed`.
fn find(name: &str, passed: &[PathBuf]) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    let is_other = |path: &Path| {
        let real = std::fs::canonicalize(path);
        real.is_ok_and(|real| !passed.contains(&real))
    };
    std::env::split_paths(&paths)
        .map(|folder| folder.join(name))
        .find(|path| is_program(path) && is_other(path))
}

fn is_program(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

/// Becomes the real program. With `input`, which was already read, it runs as
/// a child that gets it.
pub fn run(name: &str, arguments: &[OsString], input: Option<Vec<u8>>) -> Result<ExitCode> {
    let passed = std::env::var_os(PASSED).unwrap_or_default();
    let mut passed: Vec<PathBuf> = std::env::split_paths(&passed).collect();
    passed.extend(std::env::current_exe().and_then(std::fs::canonicalize));
    let program = find(name, &passed).ok_or_else(|| Error::NoProgram(name.to_owned()))?;
    let mut command = Command::new(program);
    command.args(arguments);
    if let Ok(passed) = std::env::join_paths(&passed) {
        command.env(PASSED, passed);
    }
    let Some(input) = input else {
        return Err(command.exec().into());
    };
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        // The rest, if there was too much for the iPad.
        let written = stdin
            .write_all(&input)
            .and_then(|()| std::io::copy(&mut std::io::stdin(), &mut stdin));
        match written {
            // It may not want all of it.
            Err(error) if error.kind() != ErrorKind::BrokenPipe => return Err(error.into()),
            _ => {}
        }
    }
    let status = child.wait()?;
    let code = status
        .code()
        .unwrap_or_else(|| 128 + status.signal().unwrap_or(0));
    Ok(ExitCode::from(u8::try_from(code).unwrap_or(1)))
}
