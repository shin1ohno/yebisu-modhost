//! One program under many names. Mods run `open`, `pbcopy`, `notify-send` and
//! the like, which would act on the host's own screen, where nobody sits. With
//! a folder of links to this program first on `PATH`, the request goes to the
//! iPad that shows the window. When no iPad is attached, or for anything the
//! iPad cannot do, the real program runs as if this one were not there.

mod ask;
mod error;
mod programs;
mod real;

use std::{
    ffi::OsString,
    io::{IsTerminal, Read, Write},
    path::Path,
    process::ExitCode,
};

use ask::Request;
use error::{Error, Result};
use programs::{Output, Plan, Text};

/// More than a line of the socket takes; the real program may do better.
const MAX_COPY: u64 = 900 << 10;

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
    let plan = programs::plan(name, arguments, has_input)?;
    let (requests, output) = match plan {
        Plan::Real => return real::run(name, arguments, None),
        Plan::Print(text) if ask::socket().is_some() => {
            std::io::stdout().write_all(text.as_bytes())?;
            return Ok(ExitCode::SUCCESS);
        }
        Plan::Print(_) => return real::run(name, arguments, None),
        Plan::Send(requests) => (requests, Output::Nothing),
        Plan::Copy(text) => {
            let (text, input) = match text {
                Text::Given(text) => (text, None),
                Text::Input { trim } => {
                    let mut bytes = Vec::new();
                    std::io::stdin()
                        .take(MAX_COPY + 1)
                        .read_to_end(&mut bytes)?;
                    let text = String::from_utf8(bytes.clone());
                    let (Ok(mut text), true) = (text, bytes.len() as u64 <= MAX_COPY) else {
                        return real::run(name, arguments, Some(bytes));
                    };
                    if trim && text.ends_with('\n') {
                        text.pop();
                    }
                    (text, Some(bytes))
                }
            };
            return match ask::ask(&Request::Copy { text }) {
                Ok(_) => Ok(ExitCode::SUCCESS),
                Err(_) => real::run(name, arguments, input),
            };
        }
        Plan::Paste(output) => (vec![Request::Paste], output),
    };
    let mut answer = None;
    for request in requests {
        match ask::ask(&request) {
            Ok(text) => answer = text,
            // Nobody to ask, or nobody who understands.
            Err(_) => return real::run(name, arguments, None),
        }
    }
    let end = match output {
        Output::Nothing => return Ok(ExitCode::SUCCESS),
        Output::Text => "",
        Output::Line => "\n",
    };
    // The person said no: like an empty clipboard.
    let text = answer.ok_or(Error::Refused)?;
    let mut stdout = std::io::stdout();
    stdout.write_all(text.as_bytes())?;
    if !text.ends_with('\n') {
        stdout.write_all(end.as_bytes())?;
    }
    Ok(ExitCode::SUCCESS)
}
