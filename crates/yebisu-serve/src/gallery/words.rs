//! The host's sentences about an entry. Everything taken from the entry is
//! shortened and without control characters; the client shows it as plain text.

use std::{collections::BTreeSet, path::Path};

use yebisu_gallery::{install::Opener, shorten, tools::Tool};
use yebisu_scene_wire::{
    GalleryFacts, GalleryStep, GalleryStepState, GalleryTool, limits::MAX_GALLERY_ROWS,
};

use super::entry::{Findable, Look};

/// Names in one sentence.
const MOST_NAMES: usize = 24;
/// Facts of one kind. A message has room for all kinds together.
const MOST_ROWS: usize = 80;

/// What approving means. Decided by the owner: full power, said plainly.
pub fn statement(look: &Look) -> String {
    let who = look.entry.owner();
    let others: Vec<&str> = look.others.keys().map(String::as_str).collect();
    let also = if others.is_empty() {
        String::new()
    } else {
        format!(", and that of {}", names(&others))
    };
    let loads = match look.setup.has_commands() {
        true => " What its commands load from the network is not part of that.",
        false => "",
    };
    format!(
        "If you approve, the code of {who}{also} runs on this host as you, with everything you \
         can do here: it can read, change and delete your files, start programs, use your logins \
         and keys, and send data anywhere. There is no sandbox, and nobody checked it. The \
         approval counts for exactly these files; if the author changes them, you are asked again.{loads}"
    )
}

fn names(all: &[impl AsRef<str>]) -> String {
    let shown: Vec<String> = all
        .iter()
        .take(MOST_NAMES)
        .map(|name| shorten(name.as_ref(), 80))
        .collect();
    let shown = shown.join(", ");
    match all.len().saturating_sub(MOST_NAMES) {
        0 => shown,
        more => format!("{shown} and {more} more"),
    }
}

/// What the entry asks for, in sentences.
///
/// A client that does not know steps shows these, so no command is missing here.
pub fn needs(look: &Look, found: &Findable, steps: &[GalleryStep]) -> Vec<String> {
    let findings = &found.findings;
    let mut out: Vec<String> = steps.iter().map(step).collect();
    let programs: Vec<&String> = findings.programs.iter().collect();
    if !programs.is_empty() {
        out.push(format!(
            "Starts programs of this host: {}.",
            names(&programs)
        ));
    }
    if findings.starts_others {
        out.push("Starts programs whose names are only known when it runs.".to_owned());
    }
    let hosts: Vec<&String> = findings.hosts.iter().collect();
    if findings.uses_network && !hosts.is_empty() {
        out.push(format!(
            "Uses the network. Its code names {}.",
            names(&hosts)
        ));
    } else if findings.uses_network {
        out.push("Uses the network.".to_owned());
    } else if !hosts.is_empty() {
        out.push(format!("Its code names {}.", names(&hosts)));
    }
    if findings.writes_files {
        out.push("Writes or removes files.".to_owned());
    } else if findings.reads_files {
        out.push("Reads files.".to_owned());
    }
    for tool in found
        .tools
        .iter()
        .filter(|tool| tool.is_missing)
        .take(MOST_NAMES)
    {
        out.push(missing(tool));
    }
    for (name, commit) in &look.others {
        let mods: Vec<&String> = look
            .plan
            .mods
            .iter()
            .filter(|(_, folder)| folder.repository.as_ref() == Some(name))
            .map(|(name, _)| name)
            .collect();
        let commit = commit.get(..10).unwrap_or(commit);
        out.push(format!("Brings {} of {name} ({commit}).", names(&mods)));
    }
    if out.is_empty() {
        out.push("Reading its code shows no programs, no network and no files.".to_owned());
    }
    out.truncate(MAX_GALLERY_ROWS);
    out
}

fn step(step: &GalleryStep) -> String {
    if step.command.is_empty() && step.state == GalleryStepState::Failed {
        return format!("Would put something at {}. {}", step.file, step.outcome);
    }
    if step.command.is_empty() {
        let how = if step.difference.is_empty() {
            "Makes"
        } else {
            "Changes"
        };
        return format!("{how} {}: {}.", step.file, step.title);
    }
    format!(
        "Before it first opens this runs on the host, in {}:\n{}",
        step.folder, step.command
    )
}

fn missing(tool: &Tool) -> String {
    let command = shorten(&tool.command, 300);
    let name = shorten(&tool.name, 80);
    match (name.as_str(), command.as_str()) {
        ("", command) => format!("Its documents ask you to run this on the host: {command}"),
        (name, "") => format!("Wants {name}, which is not on this host."),
        (name, command) => {
            format!("Wants {name}, which is not on this host. This installs it: {command}")
        }
    }
}

fn rows(all: impl IntoIterator<Item = String>) -> Vec<String> {
    most_notes(all.into_iter().map(|row| shorten(&row, 400)).collect())
}

/// The names in as few sentences as they fit in.
fn packed(names: &[String], sentence: impl Fn(&[String]) -> String) -> Vec<(usize, String)> {
    /// Characters of names in one sentence.
    const LENGTH: usize = 280;
    let mut out = Vec::new();
    let mut rest = names;
    while !rest.is_empty() {
        let mut length = 0;
        let fits = rest.iter().take_while(|name| {
            length += name.len() + 2;
            length <= LENGTH
        });
        let (now, later) = rest.split_at(fits.count().max(1));
        out.push((now.len(), sentence(now)));
        rest = later;
    }
    out
}

/// What an entry has in the person's home folder, those first that run by themselves.
/// `list` is the file that has all of them.
pub fn told(at_login: &[String], others: &[String], list: &Path) -> Vec<String> {
    /// A message has room for these, and for what else there is to say.
    const MOST_TOLD: usize = 60;
    /// More that run by themselves do not get a sentence each.
    const MOST_ALONE: usize = 20;
    const WHEN: &str = "when you log in or open a shell.";
    let one =
        |name: &String| format!("It put {name} into your home folder, which runs by itself {WHEN}");
    let mut all: Vec<(usize, String)> = match at_login.len() {
        0..=MOST_ALONE => at_login.iter().map(|name| (1, one(name))).collect(),
        _ => packed(at_login, |names| {
            let names = names.join(", ");
            format!("It put these into your home folder, and they run by themselves {WHEN} {names}")
        }),
    };
    all.extend(packed(others, |names| {
        let names = names.join(", ");
        format!("In your home folder it made or changed {names}.")
    }));
    let mut out: Vec<String> = Vec::new();
    let mut count = 0;
    let rows = all.len();
    for (names, sentence) in all {
        if rows > MOST_TOLD && out.len() + 1 == MOST_TOLD {
            break;
        }
        count += names;
        out.push(sentence);
    }
    let left = at_login.len() + others.len() - count;
    if left > 0 {
        let runs = match at_login.len().saturating_sub(count) {
            0 => String::new(),
            runs => format!(" {runs} of them run by themselves {WHEN}"),
        };
        out.push(format!(
            "There are {left} more files of it in your home folder.{runs} The whole list is in {}.",
            list.display()
        ));
    }
    out
}

/// What is left out is told.
pub fn most_notes(mut all: Vec<String>) -> Vec<String> {
    let more = all.len().saturating_sub(MOST_ROWS);
    if more > 0 {
        all.truncate(MOST_ROWS - 1);
        all.push(format!("… and {} more", more + 1));
    }
    all
}

/// What approving names.
pub struct Asked {
    pub hash: String,
    /// Changes to files of the person that are new to them.
    pub changes: BTreeSet<String>,
    pub steps: Vec<GalleryStep>,
    pub is_approved: bool,
    /// What it has in the person's home folder.
    pub told: Vec<String>,
}

pub fn facts(look: &Look, found: Findable, asked: Asked, picture: String) -> GalleryFacts {
    let entry = &look.entry;
    let mut notes = asked.told;
    notes.extend(look.plan.notes.iter().cloned());
    let guesses = look.plan.guesses.iter();
    notes.extend(guesses.map(|guess| {
        let (name, repository, why) = (&guess.name, &guess.repository, &guess.why);
        format!("{name} was found in {repository} by its name alone ({why})")
    }));
    if found.findings.runs_shell {
        notes.push("It runs shell scripts; not every program in them is listed.".to_owned());
    }
    let tools = found.tools.into_iter().map(|tool| GalleryTool {
        name: shorten(&tool.name, 80),
        command: tool.command,
        missing: tool.is_missing,
    });
    let others = look.others.iter();
    GalleryFacts {
        hash: asked.hash,
        source: format!(
            "https://github.com/{}/tree/{}/{}",
            entry.repository, entry.commit, entry.path
        )
        .trim_end_matches('/')
        .to_owned(),
        licence: shorten(&found.licence, 200),
        runs: rows(found.findings.programs),
        hosts: rows(found.findings.hosts),
        writes_files: found.findings.writes_files,
        tools: tools.collect(),
        others: rows(others.map(|(name, commit)| format!("{name} at {commit}"))),
        notes: rows(notes),
        approved: asked.is_approved,
        steps: asked.steps,
        yours: rows(look.setup.yours.clone()),
        left_out: rows(look.setup.left_out.clone()),
        picture,
    }
}

/// A command that works only while its mod is shown.
pub fn is_command(way: &Opener) -> bool {
    way.rule.starts_with("9 command")
}

/// The name of a way in.
pub fn way(way: &Opener) -> String {
    let title = way.title.as_deref().map(|title| shorten(title, 80));
    let name = way.args.get("name").and_then(|name| name.as_str());
    let of = shorten(name.unwrap_or(&way.of), 80);
    match way.open.as_str() {
        "layout.switch" if way.rule == "layout" => format!("Layout {of}"),
        "layout.switch" => match &way.of {
            of if of.is_empty() => "In Herdr's window".to_owned(),
            of => format!("In Herdr's window: {}", shorten(of, 80)),
        },
        "mod.open" => format!("As a dialog: {}", title.unwrap_or(of)),
        // Tabs and panes are the same in all of Herdr's windows.
        "tab.new" => "In a new tab, also of the desktop app".to_owned(),
        "pane.split" => "In a new pane, also of the desktop app".to_owned(),
        command => title.unwrap_or_else(|| shorten(command, 80)),
    }
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
