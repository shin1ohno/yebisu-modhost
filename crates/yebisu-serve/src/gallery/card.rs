//! What the steps of an entry would do, and how they stand, for the person to read
//! before the yes. All of it is worked out from the person's files as they will be when
//! the installed version is taken back, because that is what an update does first.

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use yebisu_gallery::{
    read_json, remove,
    setup::{
        Place, Setting, Work,
        settings::{Kind, app_home::is_document},
    },
    shorten,
    tree::{Room, Tree},
    visible, write_json,
};
use yebisu_scene_wire::{GalleryStep, GalleryStepState};

use super::{
    before::{self, Before, Files},
    difference::difference,
    entry::Look,
    journal::{Journal, both_of, parsed, settled_text, text_there, written},
    layers::{Layer, What},
    made::APP,
    merge::merged,
    setup::{Setups, hash_of, program_apart, version},
    without::Without,
    written::Written,
};
use crate::Result;

/// The longest difference on a card. What is not shown whole is not done.
const MOST_SHOWN: usize = 16_000;
pub(super) const PLACED: &str = "placed.json";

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
    pub fn read(folder: &Path) -> Self {
        read_json(&folder.join(PLACED)).unwrap_or_default()
    }

    pub fn write(&self, folder: &Path) -> Result<()> {
        Ok(write_json(&folder.join(PLACED), self)?)
    }

    pub fn forget(folder: &Path) -> Result<()> {
        Ok(remove(&folder.join(PLACED))?)
    }
}

/// The hash that an approval of this content names, with the changes that it shows and the
/// names that its mods get, because both stand on the card and depend on this host.
pub fn hash_with(look: &Look, changes: &[&Pending]) -> String {
    let names = look.names.iter().filter(|(name, here)| name != here);
    let names = names.flat_map(|(name, here)| [name.as_bytes(), here.as_bytes()]);
    let changes = changes.iter();
    let changes = changes.flat_map(|one| [one.id.as_bytes(), one.difference.as_bytes()]);
    let more: Vec<&[u8]> = names.chain(changes).collect();
    if more.is_empty() {
        return look.hash.clone();
    }
    let all: Vec<&[u8]> = [look.hash.as_bytes()].into_iter().chain(more).collect();
    hash_of(&all)
}

impl Pending {
    pub fn is_of_script(&self) -> bool {
        self.step.is_none()
    }
}

/// What names a change, so that a yes counts for exactly that. A file that goes as a whole
/// is a part of the name.
fn id_of_copy(path: &Path, old: &str, new: &str) -> String {
    let path = path.as_os_str().as_encoded_bytes();
    hash_of(&[b"copy", path, old.as_bytes(), new.as_bytes()])
}

/// The value is the one that is written here, with the names of this host.
fn id_of_setting(path: &Path, kind: Kind, value: &Value) -> String {
    let kind = serde_json::to_string(&kind).unwrap_or_default();
    let path = path.as_os_str().as_encoded_bytes();
    hash_of(&[
        b"setting",
        path,
        kind.as_bytes(),
        value.to_string().as_bytes(),
    ])
}

/// What a script made of its copy, and what the file would be.
fn id_of_script(path: &Path, [seen, made]: [&str; 2], old: &str) -> (Option<String>, String) {
    let id = |more: &str| {
        let path = path.as_os_str().as_encoded_bytes();
        let texts = [seen, made, more].map(str::as_bytes);
        hash_of(&[b"left", path, texts[0], texts[1], texts[2]])
    };
    match merged(seen, made, old) {
        Ok(new) => (new, id("")),
        Err(new) => (Some(new), id(old)),
    }
}

/// The name of a change that an entry has in place, as it would be asked for now. `text`
/// is the file with it, and `person` are the files without the entry.
fn id_in_place(person: &Without, layer: &Layer, text: &str) -> Option<String> {
    let old = || person.text(&layer.path).ok()?;
    match &layer.what {
        What::Setting { kind, value, .. } => Some(id_of_setting(&layer.path, *kind, value)),
        What::Script { seen, made } => {
            let texts = [seen, made].map(|path| fs::read_to_string(path).unwrap_or_default());
            let texts = texts.each_ref().map(String::as_str);
            Some(id_of_script(&layer.path, texts, &old()?).1)
        }
        What::Whole => Some(id_of_copy(&layer.path, &old()?, text)),
    }
}

/// The change of one file by another, if that can be shown.
pub(super) fn replaced(
    person: &Without,
    from: &Written,
    to: &Path,
) -> std::result::Result<Option<(String, String)>, String> {
    if !person.is_there(to) || person.has_same(to, from) {
        return Ok(None);
    }
    let old = person
        .text(to)
        .map_err(|why| format!("What is there {why}"))?;
    let new = from.text();
    let new = new.map_err(|why| format!("The entry's file {why}"))?;
    Ok(old.zip(new))
}

/// What a file of Herdr's folder is with the one of an entry on it, where both are lists of
/// things by their names, as the one of programs is: what is there stays, and what it has
/// not comes in.
pub(super) fn joined(to: &Place, old: &str, new: &str) -> Option<String> {
    let Place::App(below) = to else {
        return None;
    };
    if below.contains('/') || !below.ends_with(".json") {
        return None;
    }
    let (had, more) = (parsed(old).ok()?, parsed(new).ok()?);
    let mut all = had.clone();
    fill(&mut all, &more);
    match all == had {
        true => Some(old.to_owned()),
        false => written(&all, old).ok(),
    }
}

fn fill(all: &mut Map<String, Value>, more: &Map<String, Value>) {
    for (key, value) in more {
        match (all.get_mut(key), value) {
            (Some(Value::Object(all)), Value::Object(more)) => fill(all, more),
            (Some(_), _) => {}
            (None, _) => drop(all.insert(key.clone(), value.clone())),
        }
    }
}

impl Setups {
    /// The changes that the entry has in place. The person said yes to them, whatever lies
    /// below them by now: another entry that comes or goes changes that, and no question
    /// more is needed for what is there already.
    pub fn standing(&self, key: &str) -> BTreeSet<String> {
        let folder = self.folder(key);
        let Ok(journal) = Journal::open(&folder) else {
            return BTreeSet::new();
        };
        let person = Without::new(&folder);
        let all = journal.files();
        let all = all.filter_map(|layer| {
            let text = journal.text_of(layer)?;
            id_in_place(&person, layer, &text)
        });
        all.collect()
    }

    /// The changes to files that the person has, as an installation would make them now.
    /// Those of the version that is installed are there too, by the same names.
    pub fn pending(&self, key: &str, look: &Look) -> Result<Vec<Pending>> {
        let folder = self.folder(key);
        let person = Without::new(&folder);
        let mut out = Vec::new();
        for (at, step) in look.setup.steps.iter().enumerate() {
            let offer = self.offer(&person, key, look, &step.work);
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
        let (done, built) = (self.done(key, look), self.built(key, look));
        for left in done.left.iter().filter(|left| left.is_change) {
            if let Ok(Some(change)) = self.changed(&person, &built, &left.path) {
                out.push(Pending {
                    id: change.id,
                    step: None,
                    path: self.places.real(&left.path),
                    difference: difference(&change.old, &change.new),
                });
            }
        }
        Ok(out)
    }

    /// What a script's change of its copy means for the person's file. Nothing if that
    /// has it already; why, if it cannot be shown. `folder` is that of the version.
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
        let own = self.places.real(path);
        let old = person
            .text(&own)
            .map_err(|why| format!("{} {why}", own.display()))?
            .ok_or_else(|| format!("{} is not there", own.display()))?;
        // If all of it goes, what goes is part of the approval.
        let (new, id) = id_of_script(&own, [&seen, &made], &old);
        let Some(new) = new else {
            return Ok(None);
        };
        if difference(&old, &new).len() > MOST_SHOWN {
            return Err("the difference is too long to be shown".to_owned());
        }
        Ok(Some(Changed { old, new, id }))
    }

    /// What a step would do to what is there.
    pub(super) fn offer(&self, person: &Without, key: &str, look: &Look, work: &Work) -> Offer {
        let (change, id, shown) = match work {
            Work::Run { .. } => return Offer::Comes,
            Work::Copy { from, to } => {
                let Some((from, path)) = self.source(look, from).zip(self.target(to)) else {
                    return Offer::Comes;
                };
                if from.path.is_dir() {
                    return Offer::Comes;
                }
                let from = self.written(&self.built(key, look), &from.path, to);
                let (old, new) = match replaced(person, &from, &path) {
                    Ok(Some(both)) => both,
                    Ok(None) => return Offer::Comes,
                    Err(why) => return Offer::Stays(why),
                };
                let new = joined(to, &old, &new).unwrap_or(new);
                if old == new {
                    return Offer::Comes;
                }
                let id = id_of_copy(&path, &old, &new);
                (Some(path), id, difference(&old, &new))
            }
            Work::Setting(setting) => {
                let path = self.places.home.join(setting.agent.file());
                let value = self.filled(setting, look);
                let both = both_of(&self.folder(key));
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
                let id = id_of_setting(&path, setting.kind, &value);
                (old.is_some().then_some(path), id, shown)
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

    /// The files that a step puts somewhere, by their path below that. One without a path
    /// is that place itself. An error if nobody can list them.
    fn files_of(&self, built: &Path, look: &Look, work: &Work) -> Result<Files> {
        let Work::Copy { from, to } = work else {
            return Ok(Files::new());
        };
        let Some(from) = self.source(look, from) else {
            return Ok(Files::new());
        };
        if !from.path.is_dir() {
            return Ok([(String::new(), self.written(built, &from.path, to))].into());
        }
        let tree = Tree::list(&from.path, from.root, &mut Room::default())?;
        let files = tree.files().iter();
        let files = files.map(|file| {
            let name = file.below.to_string_lossy().into_owned();
            let led = (!is_document(&file.below)).then(|| self.led(&file.path, to));
            (name, Written::new(file.path.clone(), led.flatten()))
        });
        Ok(files.collect())
    }

    /// The places of all files that its steps put somewhere.
    fn all_places(&self, built: &Path, look: &Look) -> BTreeSet<PathBuf> {
        let mut out = BTreeSet::new();
        for step in &look.setup.steps {
            let Work::Copy { to, .. } = &step.work else {
                continue;
            };
            let files = self.files_of(built, look, &step.work).unwrap_or_default();
            if let Some(to) = self.target(to) {
                out.extend(files.keys().map(|name| to.join(name)));
            }
        }
        out
    }

    /// What the version that is installed has where this step puts something. `comes` are
    /// all places of the new one.
    fn before(
        &self,
        own: &Journal,
        (built, look): (&Path, &Look),
        at: usize,
        comes: &BTreeSet<PathBuf>,
    ) -> Before {
        let steps = &look.setup.steps;
        match steps.get(at).map(|step| &step.work) {
            Some(work @ Work::Copy { from, to }) => {
                let target = self.target(to);
                let source = self.source(look, from).map(|from| from.path);
                if let Some((from, at)) = source.zip(target.as_ref())
                    && let Some(program) = program_apart(built, &from, to)
                {
                    // What is at the place only starts it, and the one of the other version
                    // lies in the folder of that.
                    let entry = built.parent().unwrap_or(built);
                    let was = entry.join(version(&Placed::read(entry).content));
                    let was = was.join(program.strip_prefix(built).unwrap_or(&program));
                    let was = if was.is_file() { &was } else { at };
                    let new = Written::new(from.clone(), self.led(&from, to));
                    return before::file(was, &new);
                }
                let Some((to, new)) = target.zip(self.files_of(built, look, work).ok()) else {
                    return Before::Nothing;
                };
                // A list that it was added to is the person's.
                let is_it = |layer: &&Layer| layer.path == to && layer.what != What::Whole;
                match own.files().any(|layer| is_it(&layer)) {
                    true => Before::Nothing,
                    false => before::files(own, &to, &new, comes),
                }
            }
            Some(Work::Setting(setting)) => {
                let mut all = Vec::new();
                let mut place = 0;
                for (other, step) in steps.iter().enumerate() {
                    if let Work::Setting(one) = &step.work
                        && (one.agent, one.kind) == (setting.agent, setting.kind)
                    {
                        if other == at {
                            place = all.len();
                        }
                        all.push(self.filled(one, look));
                    }
                }
                let path = self.places.home.join(setting.agent.file());
                before::setting(own, &path, setting.kind, &all, place)
            }
            _ => Before::Nothing,
        }
    }

    /// The setting as it stands in the file.
    fn value(&self, setting: &Setting, look: &Look) -> String {
        let value: Value = self.filled(setting, look);
        serde_json::to_string_pretty(&value).unwrap_or_default()
    }

    /// Whether what a step puts somewhere is there now. Where something of the person's
    /// was in the way of a file of a folder, that stays, so nothing more can be done.
    fn is_there(&self, own: &Journal, built: &Path, look: &Look, work: &Work) -> bool {
        match work {
            Work::Run { .. } => false,
            Work::Copy { from, to } => {
                let Some((from, path)) = self.source(look, from).zip(self.target(to)) else {
                    return true;
                };
                if !from.path.is_dir() {
                    let written = self.written(built, &from.path, to);
                    let texts = text_there(&path).ok().flatten();
                    let texts = texts.zip(written.text().ok().flatten());
                    let is_joined = texts.is_some_and(|(now, new)| {
                        joined(to, &now, &new).is_some_and(|all| all == now)
                    });
                    let is_it = |layer: &&Layer| layer.path == path && layer.what == What::Whole;
                    return is_joined
                        || written.is_same_as(&path)
                        || own
                            .files()
                            .find(is_it)
                            .is_some_and(|one| own.text_of(one).is_some());
                }
                let files = self.files_of(built, look, work).unwrap_or_default();
                let mut files = files.keys().map(|name| path.join(name));
                files.all(|file| file.symlink_metadata().is_ok())
            }
            Work::Setting(setting) => {
                let path = self.places.home.join(setting.agent.file());
                let value = self.filled(setting, look);
                let is_it = |layer: &&Layer| {
                    let of = match &layer.what {
                        What::Setting { kind, value, .. } => Some((kind, value)),
                        _ => None,
                    };
                    layer.path == path && of == Some((&setting.kind, &value))
                };
                if let Some(layer) = own.files().find(is_it) {
                    return own.text_of(layer).is_some();
                }
                // It was there before the entry, which then put nothing there.
                text_there(&path).is_ok_and(|now| {
                    let settled = settled_text(now, setting.kind, &value, &own.both());
                    matches!(settled, Ok(None))
                })
            }
        }
    }

    /// The same for what a script made of a file of the person.
    fn is_made(&self, own: &Journal, built: &Path, path: &Path) -> bool {
        let is_it =
            |layer: &&Layer| layer.path == path && matches!(layer.what, What::Script { .. });
        if let Some(layer) = own.files().find(is_it) {
            return own.text_of(layer).is_some();
        }
        let below = match path.strip_prefix(&self.places.app) {
            Ok(below) => Path::new(APP).join(below),
            Err(_) => path
                .strip_prefix(&self.places.home)
                .unwrap_or(path)
                .to_owned(),
        };
        let now = self.changed(&Without::nothing(), built, &below.to_string_lossy());
        matches!(now, Ok(None))
    }

    /// The steps for the person, with their state: what lies there now, and what is
    /// allowed now. `new` are the changes that they did not allow yet, and `is_approved`
    /// says whether they allowed this content.
    pub fn shown(
        &self,
        key: &str,
        look: &Look,
        pending: &[Pending],
        new: &BTreeSet<String>,
        is_approved: bool,
    ) -> Vec<GalleryStep> {
        let (folder, built) = (self.folder(key), self.built(key, look));
        let done = self.done(key, look);
        let person = Without::new(&folder);
        let own = Journal::open(&folder).ok();
        let placed = Placed::read(&folder);
        let is_same = placed.content == look.hash;
        // Only an update is compared with what is there.
        let own_before = own.as_ref().filter(|own| !is_same && !own.is_empty());
        let comes = own_before.map(|_| self.all_places(&built, look));
        let comes = comes.unwrap_or_default();
        // Of a content that nobody approved yet everything waits, and no change more than
        // the rest.
        let waiting = |one: &Pending| match is_approved && new.contains(&one.id) {
            true => GalleryStepState::Asks,
            false => GalleryStepState::Waiting,
        };
        let steps = look.setup.steps.iter().enumerate().map(|(at, step)| {
            let outcome = done.outcomes.get(at);
            let waits = pending.iter().find(|one| one.step == Some(at));
            let asks = waits.is_some_and(|one| new.contains(&one.id));
            let is_done = is_same
                && !asks
                && placed.steps.contains(&at)
                && own
                    .as_ref()
                    .is_some_and(|own| self.is_there(own, &built, look, &step.work));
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
                    if both.is_some_and(|(from, to)| has_names_of(&person, &to, &from.path)) {
                        let words = "What is there by the same names stays as it is.";
                        shown.why = format!("{words} {}", shown.why);
                    }
                    let files = self.files_of(&built, look, &step.work).unwrap_or_default();
                    if let Some((words, lines)) = other_lines(&files) {
                        shown.why = format!("{words} {}", shown.why);
                        change += &lines;
                    }
                }
                Work::Setting(setting) => {
                    shown.file = format!("~/{}", setting.agent.file());
                    if waits.is_none() {
                        change = difference("", &self.value(setting, look));
                    }
                }
            }
            if let Offer::Stays(why) = self.offer(&person, key, look, &step.work)
                && !is_done
            {
                shown.state = GalleryStepState::Failed;
                shown.outcome = visible(&format!("{why}, so it stays as it is."));
                return shown;
            }
            let before = own_before.map_or(Before::Nothing, |own| {
                self.before(own, (&built, look), at, &comes)
            });
            renew(before, &mut change, &mut shown.why);
            shown.difference = visible(&change);
            shown.state = match (&step.work, outcome) {
                (Work::Run { .. }, Some(outcome)) if outcome.is_ok => GalleryStepState::Done,
                (Work::Run { .. }, Some(_)) => GalleryStepState::Failed,
                _ if is_done => GalleryStepState::Done,
                _ => waits.map_or(GalleryStepState::Waiting, waiting),
            };
            shown.outcome = outcome.map(|one| one.text.clone()).unwrap_or_default();
            shown
        });
        let mut steps: Vec<GalleryStep> = steps.collect();
        let scripts = pending.iter().filter(|one| one.is_of_script());
        // One that was allowed is made with the rest, and is told in the notes then.
        let scripts = scripts.filter(|one| {
            let own = own.as_ref();
            let is_made = || own.is_some_and(|own| self.is_made(own, &built, &one.path));
            !is_same || new.contains(&one.id) || !is_made()
        });
        steps.extend(scripts.map(|one| GalleryStep {
            title: "Change a file of yours as its script asks".to_owned(),
            why: "The script got a copy of this file and changed that.".to_owned(),
            file: match one.path.strip_prefix(&self.places.home) {
                Ok(path) => format!("~/{}", path.display()),
                Err(_) => one.path.display().to_string(),
            },
            difference: visible(&one.difference),
            state: waiting(one),
            ..GalleryStep::default()
        }));
        steps
    }
}

/// What the card says in front of the lines that are written as others than the entry has.
pub(super) const FROM_THE_ENTRY: &str = "\n From the entry's file to what is written:\n";

/// Where files are written as others than the entry has: why, and the lines if they can be
/// shown. Those of the person are not in them.
fn other_lines(files: &Files) -> Option<(String, String)> {
    let changes: Vec<(&String, String)> = files
        .iter()
        .filter_map(|(name, file)| {
            let (old, new) = file.change()?;
            Some((name, difference(&old, new)))
        })
        .collect();
    let count = changes.len();
    let all = changes.iter().map(|(name, lines)| match name.as_str() {
        "" => lines.clone(),
        name => format!(" {name}:\n{lines}"),
    });
    let all = all.collect::<Vec<_>>().join("\n");
    let what = match count {
        0 => return None,
        1 => "It is written so that it finds Herdr's folder and window for the iPad.".to_owned(),
        count => format!(
            "{count} of its files are written so that they find Herdr's folder and window for the iPad."
        ),
    };
    match all.len() > MOST_SHOWN {
        true => Some((
            format!("{what} There is no room here for their lines."),
            String::new(),
        )),
        false => Some((what, FROM_THE_ENTRY.to_owned() + &all)),
    }
}

/// Where a version keeps its copy of a folder that it puts there.
pub(super) fn own_copy(built: &Path, to: &Place) -> Option<PathBuf> {
    let (Place::Home(below) | Place::App(below)) = to else {
        return None;
    };
    Some(built.join("files").join(below.trim_end_matches('/')))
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
