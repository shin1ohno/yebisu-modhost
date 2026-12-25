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

/// The next program of this name on `PATH` that is not this one.
fn find(name: &str) -> Option<PathBuf> {
    let own = std::env::current_exe().and_then(std::fs::canonicalize).ok();
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|folder| folder.join(name))
        .find(|path| is_program(path) && std::fs::canonicalize(path).ok() != own)
}

fn is_program(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|about| about.is_file() && about.permissions().mode() & 0o111 != 0)
}

/// Becomes the real program. With `input`, which was already read, it runs as
/// a child that gets it.
pub fn run(name: &str, arguments: &[OsString], input: Option<Vec<u8>>) -> Result<ExitCode> {
    let program = find(name).ok_or_else(|| Error::NoProgram(name.to_owned()))?;
    let mut command = Command::new(program);
    command.args(arguments);
    let Some(input) = input else {
        return Err(command.exec().into());
    };
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    if let Some(mut stdin) = child.stdin.take() {
        match stdin.write_all(&input) {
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
