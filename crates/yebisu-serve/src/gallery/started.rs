//! What an entry puts into the person's home folder is started by an agent or from a
//! terminal, with the environment of the desktop app or with none. There `HERDR_APP_HOME`
//! names another folder or nothing, and on a host without that app nobody finds a
//! `herdr-app`. So a small program of ours stands in front of such a command and sets both
//! right. It is a file, and no variables in the line, because where the window's program
//! lies can change while the line stays. It starts nothing else and waits for nothing: if
//! the window is gone, what was started finds that out by itself.

use std::{fs, os::unix::fs::PermissionsExt, path::Path, sync::LazyLock};

use yebisu_gallery::{
    place::text::Pattern,
    setup::{
        quoted,
        settings::app_home::{called, changed, is_document},
    },
    write,
};

use crate::{Result, places::Places};

/// What makes a command more than words.
const OPERATORS: [char; 8] = ['|', '&', ';', '<', '>', '(', '`', '\n'];

/// JavaScript that Node, Bun or Deno runs.
static FOR_NODE: LazyLock<Pattern> = LazyLock::new(|| {
    const MODULES: &str = "node:|(?:child_process|fs|os|path)[\"'/]";
    Pattern::new(format!(
        r#"\A#!|\b(?:from|import|require\()\s*["'](?:{MODULES})|\bBun\.\w"#
    ))
});

/// Writes it, and the program that stands in for Herdr's own where a text names that.
/// Call it before anything leads there.
pub fn prepare(places: &Places) -> Result<()> {
    let program = places.herdr_program();
    let folder = program.parent().unwrap_or(&program).to_string_lossy();
    let front = format!(
        "#!/bin/sh\n\
         # Of yebisu-modhost. Runs a command for Herdr's window on the iPad, whose folder is\n\
         # another one than that of the desktop app.\n\
         HERDR_APP_HOME={}\n\
         PATH=\"${{PATH:-/usr/bin:/bin}}\":{}\n\
         export HERDR_APP_HOME PATH\n\
         exec \"$@\"\n",
        shell_word(&places.app.to_string_lossy()),
        shell_word(&folder),
    );
    let herdr = format!(
        "#!/bin/sh\n# Of yebisu-modhost: Herdr's program for the window on the iPad.\n\
         exec {} herdr-app \"$@\"\n",
        shell_word(&places.for_ipad().to_string_lossy())
    );
    put(&places.for_ipad(), &front)?;
    put(&places.herdr_for_ipad(), &herdr)
}

/// After a `=` or a `:` a `~` would be another folder, so nothing is left to the shell.
fn shell_word(word: &str) -> String {
    format!("'{}'", word.replace('\'', r"'\''"))
}

/// Writes a program.
fn put(path: &Path, text: &str) -> Result<()> {
    if fs::read(path).is_ok_and(|there| there == text.as_bytes()) {
        return Ok(());
    }
    write(path, text.as_bytes())?;
    Ok(fs::set_permissions(
        path,
        fs::Permissions::from_mode(0o755),
    )?)
}

/// A program that starts another one for the iPad's window.
pub fn starter(places: &Places, program: &Path) -> String {
    let front = places.for_ipad();
    format!(
        "#!/bin/sh\n# Of yebisu-modhost: starts the program of an entry for the window on the iPad.\n\
         exec {} {} \"$@\"\n",
        shell_word(&front.to_string_lossy()),
        shell_word(&program.to_string_lossy())
    )
}

/// The same for a command in the settings of an agent. Once is enough.
pub fn in_front(places: &Places, command: &str) -> String {
    let front = quoted(&places.for_ipad().to_string_lossy());
    if command.contains(&front) {
        return command.to_owned();
    }
    let first = command.split_whitespace().next().unwrap_or_default();
    let sets = first
        .split_once('=')
        .is_some_and(|(name, _)| !name.contains(['/', '"', '\'']));
    match command.contains(OPERATORS) {
        true => format!("{front} sh -c {}", quoted(command)),
        false if sets => format!("{front} env {command}"),
        false => format!("{front} {command}"),
    }
}

/// The text of a script or of a word to an agent in the folder of a mod, where it starts
/// Herdr's program: what lies there can be started from a terminal too. What only the mod
/// itself is made of stays; the window runs that, and it has no modules of Node.
pub fn in_a_mod(places: &Places, path: &Path) -> Option<String> {
    with_herdr(path, &places.herdr_for_ipad().to_string_lossy())
}

/// Whether a file of a mod is another one here for that.
pub fn is_changed_in_a_mod(path: &Path) -> bool {
    with_herdr(path, "").is_some()
}

fn with_herdr(path: &Path, program: &str) -> Option<String> {
    let end = path.extension().and_then(|end| end.to_str());
    if end == Some("json") || is_document(path) {
        return None;
    }
    changed(path, &|text| {
        let is_of_the_mod = end == Some("js") && !FOR_NODE.is_in(text);
        (!is_of_the_mod).then(|| called(text, program))?
    })
}

/// The same for a file that the session starts something by: a unit of systemd, an entry of
/// the desktop's autostart or an agent of launchd. Nothing if it is none of them.
pub fn in_service(places: &Places, name: &Path, text: &str) -> Option<String> {
    let front = places.for_ipad();
    let front = front.to_string_lossy();
    // Each of them has other rules for what has a space in it.
    if front.contains(char::is_whitespace) || text.contains(&*front) {
        return None;
    }
    let after = |line: &str, key: &str| {
        let rest = line.strip_prefix(key)?;
        let command = rest.trim_start_matches(['@', '-', ':', '+', '!', '|']);
        let marks = &rest[..rest.len() - command.len()];
        (!command.trim().is_empty()).then(|| format!("{key}{marks}{front} {command}"))
    };
    let lines = |key: &str| {
        let lines = text.split_inclusive('\n');
        lines
            .map(|line| after(line, key).unwrap_or_else(|| line.to_owned()))
            .collect()
    };
    let new: String = match name.extension()?.to_str()? {
        "service" => lines("ExecStart="),
        "desktop" => lines("Exec="),
        "plist" => {
            let (before, rest) = text.split_once("<key>ProgramArguments</key>")?;
            let (gap, rest) = rest.split_once("<array>")?;
            let front = front.replace('&', "&amp;").replace('<', "&lt;");
            format!("{before}<key>ProgramArguments</key>{gap}<array><string>{front}</string>{rest}")
        }
        _ => return None,
    };
    (new != text).then_some(new)
}

#[cfg(test)]
#[path = "started_tests.rs"]
mod tests;
