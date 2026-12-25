//! One program under many names. Mods run `open`, `pbcopy`, `notify-send` and
//! the like, which would act on the host's own screen, where nobody sits. With
//! a folder of links to this program first on `PATH`, the request goes to the
//! iPad that shows the window. When no iPad is attached, or for anything the
//! iPad cannot do, the real program runs as if this one were not there.

mod ask;
mod clipboard;
mod error;
mod input;
mod osascript;
mod programs;
mod real;
mod sound;

use std::{
    ffi::OsString,
    fs::File,
    io::{IsTerminal, Read, Write},
    path::Path,
    process::ExitCode,
};

use ask::Request;
use error::{Error, Result};
use programs::Plan;

fn main() -> ExitCode {
    let mut arguments = std::env::args_os();
    let called = arguments.next().unwrap_or_default();
    let name = Path::new(&called).file_name().unwrap_or_default();
    let name = name.to_string_lossy().into_owned();
    let arguments: Vec<OsString> = arguments.collect();
    match run(&name, &arguments) {
        Ok(code) => code,
        Err(error) => {
            eprintln!("{name}: {error}");
            error.exit_code()
        }
    }
}

fn run(name: &str, arguments: &[OsString]) -> Result<ExitCode> {
    let has_input = !std::io::stdin().is_terminal();
    // What was read cannot be read again by the real program.
    let (requests, print, read) = match programs::plan(name, arguments, has_input)? {
        Plan::Send { requests, print } => (Some(requests), print, None),
        Plan::Print(text) if ask::socket().is_some() => (Some(Vec::new()), text, None),
        Plan::Real | Plan::Print(_) => (None, String::new(), None),
        Plan::Paste { primary, ends_line } => {
            return match ask::ask(&Request::Paste { primary }) {
                Ok(text) => print_clipboard(text, ends_line),
                Err(_) => real::run(name, arguments, None),
            };
        }
        Plan::Read(input) => {
            let mut bytes = Vec::new();
            let mut stdin = std::io::stdin();
            stdin
                .by_ref()
                .take(input::MAX_BYTES + 1)
                .read_to_end(&mut bytes)?;
            let requests = input::requests(input, &bytes).unwrap_or_default();
            (requests, String::new(), Some(bytes))
        }
        Plan::File(path, input) => {
            let mut bytes = Vec::new();
            let file = File::open(path).and_then(|file| {
                let mut file = file.take(input::MAX_BYTES + 1);
                file.read_to_end(&mut bytes)
            });
            let requests = file.map_err(Error::from);
            let requests = requests.and_then(|_| input::requests(input, &bytes));
            (requests.unwrap_or_default(), String::new(), None)
        }
    };
    let Some(requests) = requests else {
        return real::run(name, arguments, read);
    };
    for (at, request) in requests.iter().enumerate() {
        match ask::ask(request) {
            Ok(_) => {}
            // Nobody to ask, or nobody who understands. Later ones would be
            // done twice by the real program.
            Err(_) if at == 0 => return real::run(name, arguments, read),
            Err(error) => return Err(error),
        }
    }
    std::io::stdout().write_all(print.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}

fn print_clipboard(text: Option<String>, ends_line: bool) -> Result<ExitCode> {
    // The person said no: like an empty clipboard.
    let mut text = text.ok_or(Error::Refused)?;
    if ends_line && !text.ends_with('\n') {
        text.push('\n');
    }
    std::io::stdout().write_all(text.as_bytes())?;
    Ok(ExitCode::SUCCESS)
}
