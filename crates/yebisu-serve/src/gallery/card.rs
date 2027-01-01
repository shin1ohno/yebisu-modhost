//! What the steps of an entry would do, and how they stand, for the person to read
//! before the yes. All of it is worked out from the person's files as they will be when
//! the installed version is taken back, because that is what an update does first.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use yebisu_gallery::{
    read_json, remove,
    setup::{Place, Setting, Work},
    shorten, visible, write_json,
};
use yebisu_scene_wire::{GalleryStep, GalleryStepState};

use super::{
    before::{self, Before},
    difference::difference,
    entry::Look,
    journal::{Journal, both_of, settled_text, text_there},
    merge::merged,
    setup::{Setups, hash_of},
    without::Without,
};
use crate::Result;

/// The longest difference on a card. What is not shown whole is not done.
const MOST_SHOWN: usize = 16_000;
const PLACED: &str = "placed.json";

/// A change to a file of the person that waits for a yes.
#[derive(Clone, Debug, PartialEq)]
pub struct Pending {
    /// Names exactly this change.
    pub id: String,
    /// Of the step it belongs to; nothing if a script made it.
    pub(super) step: Option<usize>,
    pub(super) path: PathBuf,
    difference: String,
}

/// A file of the person as it is and as a script wants it.
pub(super) struct Changed {
    pub old: String,
    pub new: String,
    id: String,
}

/// What a step that runs nothing comes to.
pub(super) enum Offer {
    /// Something comes where nothing was, or is there already.
    Comes,
    /// A file of the person changes. The text in the middle names the change.
    Changes(PathBuf, String, String),
    /// Something is there, or would be, that cannot be shown whole. So it is not done.
    Stays(String),
}

/// Which steps are in place, and of which content. What lies in a place tells neither:
/// it can be of the version before.
#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Placed {
    /// The hash of everything that was installed with them.
    pub content: String,
    pub steps: BTreeSet<usize>,
}

impl Placed {
    /// One that cannot be read says nothing.
    fn read(folder: &Path) -> Self {
        read_json(&folder.join(PLACED)).unwrap_or_default()
    }

    pub fn write(&self, folder: &Path) -> Result<()> {
        Ok(write_json(&folder.join(PLACED), self)?)
    }

    pub fn forget(folder: &Path) -> Result<()> {
        Ok(remove(&folder.join(PLACED))?)
    }
}

/// The hash that an approval of this content names, with the changes it shows.
pub fn hash_with(content: &str, changes: &[&Pending]) -> String {
    if changes.is_empty() {
        return content.to_owned();
    }
    let all = changes
        .iter()
        .flat_map(|one| [one.id.as_bytes(), one.difference.as_bytes()]);
    let all: Vec<&[u8]> = [content.as_bytes()].into_iter().chain(all).collect();
    hash_of(&all)
}

/// The change of one file by another, if that can be shown.
pub(super) fn replaced(
    person: &Without,
    from: &Path,
    to: &Path,
) -> std::result::Result<Option<(String, String)>, String> {
    if !person.is_there(to) || person.has_same(to, from) {
        return Ok(None);
    }
    let old = person
        .text(to)
        .map_err(|why| format!("What is there {why}"))?;
    let new = text_there(from).map_err(|why| format!("The entry's file {why}"))?;
    Ok(old.zip(new))
}

impl Setups {
    /// The changes to files that the person has, as an installation would make them now.
    /// Those of the version that is installed are there too, by the same names.
    pub fn pending(&self, key: &str, look: &Look) -> Result<Vec<Pending>> {
        let folder = self.folder(key);
        let person = Without::new(&folder);
        let mut out = Vec::new();
        for (at, step) in look.setup.steps.iter().enumerate() {
            let offer = self.offer(&person, &folder, look, &step.work);
            let Offer::Changes(path, id, difference) = offer else {
                continue;
            };
            out.push(Pending {
                id,
                step: Some(at),
                path,
                difference,
            });
        }
        let done = self.done(key);
        if done.steps != look.steps {
            return Ok(out);
        }
        for left in done.left.iter().filter(|left| left.is_change) {
            if let Ok(Some(change)) = self.changed(&person, &folder, &left.path) {
                out.push(Pending {
                    id: change.id,
                    step: None,
                    path: self.places.home.join(&left.path),
                    difference: difference(&change.old, &change.new),
                });
            }
        }
        Ok(out)
    }

    /// What a script's change of its copy means for the person's file. Nothing if that
    /// has it already; why, if it cannot be shown.
    pub(super) fn changed(
        &self,
        person: &Without,
        folder: &Path,
        path: &str,
    ) -> std::result::Result<Option<Changed>, String> {
        let text = |of: &str| {
            let path = folder.join(of).join(path);
            let text = text_there(&path).map_err(|why| format!("{} {why}", path.display()))?;
            text.ok_or_else(|| format!("{} is not there", path.display()))
        };
        let (seen, made) = (text("seen")?, text("home")?);
        let own = self.places.home.join(path);
        let old = person
            .text(&own)
            .map_err(|why| format!("{} {why}", own.display()))?
            .ok_or_else(|| format!("{} is not there", own.display()))?;
        let id = |more: &str| {
            let parts = ["left", path, &seen, &made, more];
            hash_of(&parts.map(str::as_bytes))
        };
        let (new, id) = match merged(&seen, &made, &old) {
            Ok(None) => return Ok(None),
            Ok(Some(new)) => (new, id("")),
            // All of it goes, so what goes is part of the approval.
            Err(new) => (new, id(&old)),
        };
        if difference(&old, &new).len() > MOST_SHOWN {
            return Err("the difference is too long to be shown".to_owned());
        }
        Ok(Some(Changed { old, new, id }))
    }

    /// What a step would do to what is there.
    pub(super) fn offer(&self, person: &Without, folder: &Path, look: &Look, work: &Work) -> Offer {
        let (change, id, shown) = match work {
            Work::Run { .. } => return Offer::Comes,
            Work::Copy { from, to } => {
                let Some((from, path)) = self.source(look, from).zip(self.target(to)) else {
                    return Offer::Comes;
                };
                if from.is_dir() {
                    return Offer::Comes;
                }
                let (old, new) = match replaced(person, &from, &path) {
                    Ok(Some(both)) => both,
                    Ok(None) => return Offer::Comes,
                    Err(why) => return Offer::Stays(why),
                };
                // All of it goes, so what goes is part of the approval.
                let name = path.as_os_str().as_encoded_bytes();
                let id = hash_of(&[b"copy", name, old.as_bytes(), new.as_bytes()]);
                (Some(path), id, difference(&old, &new))
            }
            Work::Setting(setting) => {
                let path = self.places.home.join(setting.agent.file());
                let value = self.filled(setting, &str::to_owned);
                let both = both_of(folder);
                let old = person.text(&path).map_err(Into::into);
                let settled = old.and_then(|old| settled_text(old, setting.kind, &value, &both));
                let settled = match settled {
                    Ok(Some(settled)) => settled,
                    Ok(None) => return Offer::Comes,
                    Err(error) => return Offer::Stays(format!("The settings: {error}")),
                };
                let old = settled.old.as_deref();
                let mut shown = difference(old.unwrap_or_default(), &settled.new);
                // The entry's command stands in there, and not in the settings.
                if let Some(script) = settled.script() {
                    let name = both.display();
                    shown += &format!("\n {name} is new:\n{}", difference("", script));
                }
                let id = serde_json::to_string(setting).unwrap_or_default();
                let change = old.is_some().then_some(path);
                (change, hash_of(&[id.as_bytes()]), shown)
            }
        };
        match change {
            _ if shown.len() > MOST_SHOWN => {
                Offer::Stays("The difference is too long to be shown".to_owned())
            }
            Some(path) => Offer::Changes(path, id, shown),
            None => Offer::Comes,
        }
    }

    /// What the version that is installed has where this step puts something.
    fn before(&self, own: &Journal, look: &Look, at: usize) -> Before {
        match look.setup.steps.get(at).map(|step| &step.work) {
            Some(Work::Copy { from, to }) => {
                let Some((from, path)) = self.source(look, from).zip(self.target(to)) else {
                    return Before::Nothing;
                };
                match (from.is_dir(), own_copy(own, to)) {
                    (true, Some(old)) => before::folder(own, &old, &from),
                    (true, None) => Before::Nothing,
                    _ => before::file(own, &from, &path),
                }
            }
            Some(Work::Setting(setting)) => {
                let mut all = Vec::new();
                let mut place = 0;
                for (other, step) in look.setup.steps.iter().enumerate() {
                    if let Work::Setting(one) = &step.work
                        && (one.agent, one.kind) == (setting.agent, setting.kind)
                    {
                        if other == at {
                            place = all.len();
                        }
                        all.push(self.filled(one, &str::to_owned));
                    }
                }
                let path = self.places.home.join(setting.agent.file());
                before::setting(own, &path, setting.kind, &all, place)
            }
            _ => Before::Nothing,
        }
    }

    /// The setting as it stands in the file.
    fn value(&self, setting: &Setting) -> String {
        let value: Value = self.filled(setting, &str::to_owned);
        serde_json::to_string_pretty(&value).unwrap_or_default()
    }

    /// The steps for the person, with their state. `new` are the changes that they did
    /// not allow yet.
    pub fn shown(
        &self,
        key: &str,
        look: &Look,
        pending: &[Pending],
        new: &BTreeSet<String>,
    ) -> Vec<GalleryStep> {
        let done = self.done(key);
        let is_done = done.steps == look.steps && !look.setup.steps.is_empty();
        let folder = self.folder(key);
        let person = Without::new(&folder);
        let own = Journal::open(&folder).ok();
        let placed = Placed::read(&folder);
        let is_same = placed.content == look.hash;
        let steps = look.setup.steps.iter().enumerate().map(|(at, step)| {
            let outcome = done.outcomes.get(at).filter(|_| is_done);
            let is_in = is_same && placed.steps.contains(&at);
            let waits = pending.iter().find(|one| one.step == Some(at));
            let mut shown = GalleryStep {
                title: shorten(&step.title, 300),
                why: shorten(&step.why, 400),
                ..GalleryStep::default()
            };
            let mut change = waits.map_or_else(String::new, |one| one.difference.clone());
            match &step.work {
                Work::Run { script, folder, .. } => {
                    shown.command = visible(script);
                    shown.folder = visible(&folder.shown());
                }
                Work::Copy { from, to } => {
                    shown.file = visible(&to.shown());
                    let both = self.source(look, from).zip(self.target(to));
                    if both.is_some_and(|(from, to)| !is_in && has_names_of(&person, &to, &from)) {
                        let words = "What is there by the same names stays as it is.";
                        shown.why = format!("{words} {}", shown.why);
                    }
                }
                Work::Setting(setting) => {
                    shown.file = format!("~/{}", setting.agent.file());
                    if waits.is_none() {
                        change = difference("", &self.value(setting));
                    }
                }
            }
            if let Offer::Stays(why) = self.offer(&person, &folder, look, &step.work)
                && !is_in
            {
                shown.state = GalleryStepState::Failed;
                shown.outcome = visible(&format!("{why}, so it stays as it is."));
                return shown;
            }
            let before = match &own {
                Some(own) if !is_same => self.before(own, look, at),
                _ => Before::Nothing,
            };
            renew(before, &mut change, &mut shown.why);
            shown.difference = visible(&change);
            shown.state = match (&step.work, outcome) {
                (Work::Run { .. }, Some(outcome)) if outcome.is_ok => GalleryStepState::Done,
                (Work::Run { .. }, Some(_)) => GalleryStepState::Failed,
                (Work::Copy { .. } | Work::Setting(_), _) if is_in => GalleryStepState::Done,
                _ => GalleryStepState::Waiting,
            };
            shown.outcome = outcome.map(|one| one.text.clone()).unwrap_or_default();
            shown
        });
        let mut steps: Vec<GalleryStep> = steps.collect();
        let scripts = pending.iter().filter(|one| one.step.is_none());
        // One that was allowed is made with the rest, and is told in the notes then.
        let scripts = scripts.filter(|one| !is_same || new.contains(&one.id));
        steps.extend(scripts.map(|one| GalleryStep {
            title: "Change a file of yours as its script asks".to_owned(),
            why: "The script got a copy of this file and changed that.".to_owned(),
            file: match one.path.strip_prefix(&self.places.home) {
                Ok(path) => format!("~/{}", path.display()),
                Err(_) => one.path.display().to_string(),
            },
            difference: visible(&one.difference),
            state: match new.contains(&one.id) {
                true => GalleryStepState::Asks,
                false => GalleryStepState::Waiting,
            },
            ..GalleryStep::default()
        }));
        steps
    }
}

/// Where the entry keeps its copy of a folder that it puts there.
pub(super) fn own_copy(own: &Journal, to: &Place) -> Option<PathBuf> {
    let (Place::Home(below) | Place::App(below)) = to else {
        return None;
    };
    let files = own.folder().join("files");
    Some(files.join(below.trim_end_matches('/')))
}

/// Whether a folder of the person has something by a name of the entry's folder.
fn has_names_of(person: &Without, to: &Path, from: &Path) -> bool {
    if !from.is_dir() || !person.is_folder(to) {
        return false;
    }
    let mut names = fs::read_dir(from).into_iter().flatten().flatten();
    names.any(|one| person.is_there(&to.join(one.file_name())))
}

/// Says what becomes of the one of the version that is installed. That stands before the
/// words of the entry, which can end in the middle of a command.
fn renew(before: Before, change: &mut String, why: &mut String) {
    const OTHER: &str =
        "The version that is installed has another one there, which this one replaces.";
    let words = match before {
        Before::Nothing => return,
        Before::Same => "The version that is installed has the same there.".to_owned(),
        Before::Other(text) if change.len() + text.len() <= MOST_SHOWN => {
            if !change.is_empty() {
                *change += "\n From the version that is installed to this one:\n";
            }
            *change += &text;
            OTHER.to_owned()
        }
        Before::Other(_) | Before::Unshown => {
            format!("{OTHER} How they differ cannot be shown here.")
        }
    };
    *why = format!("{words} {why}");
}
