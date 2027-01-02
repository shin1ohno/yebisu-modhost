//! Reading an entry: its files at the indexed commit, where it belongs, what its
//! code would do, and the hash an approval names. Runs and installs nothing.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::PathBuf,
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, SystemTime},
};

use sha2::{Digest, Sha256};
use yebisu_gallery::{
    content::content_hash,
    index::{Cache, Curl, Fetch, Listed, Listing, Local, OFFICIAL},
    install::Names,
    licence::licence,
    packages::for_host,
    place::{Entry, Index, Plan, Planner, Shipped, text::within},
    scan::{Findings, code_of, scan_plan},
    setup::{self, Setup, Work},
    store::{Checkout, Checkouts, GITHUB, Store},
    tools::{Programs, Tool, wanted},
};

use super::needed;
use crate::{Error, Result, places::Places};

/// How long a list waits for a newer index when it has an old one.
const PATIENCE: Duration = Duration::from_secs(4);
/// Without any index, for as long as a download may take.
const LONG_PATIENCE: Duration = Duration::from_secs(320);
/// Other repositories that one entry may bring along.
const MOST_OTHERS: usize = 8;
/// A repository that only an entry names and the gallery does not know.
const SMALL: u64 = 60 << 20;
/// For telling what an entry's files say.
const FIND_TIME: Duration = Duration::from_secs(20);

type Read = (Option<SystemTime>, Arc<Listing>);

pub struct Reader {
    cache: Cache,
    fetch: &'static (dyn Fetch + Sync),
    pub store: Store,
    pub shipped: Shipped,
    pub programs: Programs,
    /// The index as it was read last.
    listing: Mutex<Option<Read>>,
}

/// An entry that was read.
pub struct Look {
    pub entry: Listed,
    pub plan: Plan,
    /// Of everything that would be installed.
    pub hash: String,
    /// The commits of the other repositories in the plan.
    pub others: BTreeMap<String, String>,
    pub root: PathBuf,
    /// What it needs beside its files.
    pub setup: Setup,
    /// The names that its mods get in the app, where they are others than in the entry.
    /// They depend on what else is there, so they are worked out after it was read.
    pub names: Names,
}

impl Look {
    /// What a mod of it is called in the app.
    pub fn name_here<'a>(&'a self, name: &'a str) -> &'a str {
        self.names.get(name).map_or(name, String::as_str)
    }
}

/// What it tells beside the plan.
pub struct Findable {
    pub findings: Findings,
    pub tools: Vec<Tool>,
    pub licence: String,
}

/// One hash for several texts that have no spaces.
fn hash_of(parts: &[&str]) -> String {
    let hash = Sha256::digest(parts.join(" "));
    hash.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// A command can run any file of the repositories, and a copy takes one that is in no
/// mod. So their commits are a part of these steps, whatever their text is.
fn hash_of_steps(setup: &Setup, commit: &str, others: &BTreeMap<String, String>) -> String {
    let mut steps = setup.steps.iter();
    let hash = setup.hash();
    if steps.all(|step| matches!(step.work, Work::Setting(_))) {
        return hash;
    }
    let others = others.iter().flat_map(|(name, commit)| [name, commit]);
    let all = [hash.as_str(), commit].into_iter();
    let all: Vec<&str> = all.chain(others.map(String::as_str)).collect();
    hash_of(&all)
}

fn address(variable: &str, usual: &str) -> String {
    std::env::var(variable)
        .ok()
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| usual.to_owned())
}

impl Reader {
    /// `YEBISU_GALLERY` and `YEBISU_REPOSITORIES` name folders to use in the place
    /// of the official index and of GitHub.
    pub fn new(places: &Places, programs: Programs, version: &str) -> Result<Self> {
        let mut shipped = Shipped::read(&places.defaults())?;
        if !version.is_empty() {
            shipped.version.get_or_insert_with(|| version.to_owned());
        }
        let index = address("YEBISU_GALLERY", OFFICIAL);
        Ok(Self {
            fetch: if index.starts_with('/') {
                &Local
            } else {
                &Curl
            },
            cache: Cache::new(places.index(), &index),
            store: Store::new(places.store(), &address("YEBISU_REPOSITORIES", GITHUB)),
            shipped,
            programs,
            listing: Mutex::default(),
        })
    }

    /// The index, renewed if that is due and does not take long.
    pub fn listing(&self) -> Result<Arc<Listing>> {
        if self.cache.is_due() {
            let (done, wait) = mpsc::channel();
            let (cache, fetch) = (self.cache.clone(), self.fetch);
            thread::spawn(move || {
                let _ = done.send(cache.renew(fetch, false));
            });
            let _ = wait.recv_timeout(if self.cache.is_here() {
                PATIENCE
            } else {
                LONG_PATIENCE
            });
        }
        self.read()
    }

    /// Asks for a newer index now, whenever the last one came.
    pub fn renew(&self) -> Result<Arc<Listing>> {
        self.cache.renew(self.fetch, true)?;
        self.read()
    }

    fn read(&self) -> Result<Arc<Listing>> {
        let mut kept = self.listing.lock().unwrap_or_else(PoisonError::into_inner);
        let stamp = self.cache.stamp();
        if let Some((at, listing)) = &*kept
            && *at == stamp
        {
            return Ok(listing.clone());
        }
        let listing = Arc::new(self.cache.read()?);
        *kept = Some((stamp, listing.clone()));
        Ok(listing)
    }

    /// Fetches and plans an entry. `pinned` names the commits of other
    /// repositories for an entry that is installed; without it the indexed ones
    /// are taken.
    pub fn look(
        &self,
        entry: Listed,
        pinned: Option<&BTreeMap<String, String>>,
        say: &dyn Fn(&str),
    ) -> Result<Look> {
        if self.store.get(&entry.commit).is_none() {
            say(&format!("Fetching {}", entry.repository));
        }
        let root = self.store.fetch(&entry.repository, &entry.commit)?;
        // An installed entry can be read again without the index.
        let listing = self.read().unwrap_or_default();
        let mut index = Index::known();
        listing.complete(&mut index);
        let mut checkouts = Checkouts::default();
        let mut others = BTreeMap::new();
        let mut unknown = BTreeSet::new();
        let mut plan = loop {
            let planner = Planner {
                shipped: &self.shipped,
                index: &index,
                shelf: &checkouts,
            };
            let plan = planner.plan(Entry {
                repository: &entry.repository_name(),
                root: &root,
                path: &entry.path,
                kind: entry.kind,
                layout_files: &entry.layout_files,
            })?;
            let missing = plan.fetch.iter().map(|other| other.repository.clone());
            let missing: BTreeSet<String> = missing
                .filter(|name| !checkouts.0.contains_key(name) && !unknown.contains(name))
                .collect();
            if missing.is_empty() {
                break plan;
            }
            for name in missing {
                let known = match pinned {
                    Some(pinned) => pinned
                        .get(&name)
                        .map(|commit| (name.clone(), commit.clone())),
                    None => match listing.repository(&name) {
                        Some((repository, commit)) => {
                            Some((repository.to_owned(), commit.to_owned()))
                        }
                        None => self.companion(&plan, &name),
                    },
                };
                let Some((repository, commit)) = known.filter(|_| others.len() < MOST_OTHERS)
                else {
                    unknown.insert(name);
                    continue;
                };
                say(&format!("Fetching {repository}, which it needs"));
                let is_known = listing.repository(&name).is_some();
                let folder = if is_known {
                    self.store.fetch(&repository, &commit)?
                } else {
                    self.store.fetch_at_most(&repository, &commit, SMALL)?
                };
                others.insert(name.clone(), commit.clone());
                checkouts.0.insert(name, Checkout { folder, commit });
            }
        };
        // Its key tells a mod entry and a layout entry of one folder apart.
        plan.id.clone_from(&entry.key);
        let used: BTreeSet<&String> = plan
            .mods
            .values()
            .filter_map(|folder| folder.repository.as_ref())
            .collect();
        others.retain(|name, _| used.contains(name));
        let setup = within(FIND_TIME, || {
            let mut setup = setup::find(&plan, &root, &entry.repository);
            let needed = needed::steps(&plan, &setup, &root);
            setup.steps.extend(needed);
            setup.left_out.extend(needed::left_out(&plan));
            setup
        })?;
        let mut hash = content_hash(&plan)?;
        let steps = hash_of_steps(&setup, &entry.commit, &others);
        if !setup.steps.is_empty() {
            hash = hash_of(&[&hash, &steps]);
        }
        Ok(Look {
            entry,
            plan,
            hash,
            others,
            root,
            setup,
            names: Names::new(),
        })
    }

    /// A repository that the gallery does not know and the entry's own files name,
    /// with the commit its link leads to now.
    fn companion(&self, plan: &Plan, name: &str) -> Option<(String, String)> {
        let mut named = plan.fetch.iter();
        let named = named.find(|other| other.is_companion && other.repository == name)?;
        let commit = self.store.resolve(name, named.reference.as_deref());
        Some((name.to_owned(), commit.ok()??))
    }

    pub fn find(&self, look: &Look) -> Result<Findable> {
        Ok(within(FIND_TIME, || self.find_in_time(look))?)
    }

    fn find_in_time(&self, look: &Look) -> Findable {
        let folders: Vec<_> = look
            .plan
            .mods
            .values()
            .map(|folder| folder.folder.as_path())
            .collect();
        let tools = wanted(&look.root, &look.plan.base, &folders, &self.programs);
        let is_provided = |name: &str| {
            look.setup.steps.iter().any(|step| match &step.work {
                Work::Run { provides, .. } => provides.iter().any(|other| other == name),
                _ => false,
            })
        };
        let code = code_of(&look.plan);
        Findable {
            findings: scan_plan(&look.plan),
            tools: for_host(tools, &code, &is_provided, &self.programs),
            licence: licence(&look.root, &look.plan.base),
        }
    }

    pub fn entry(&self, key: &str) -> Result<Listed> {
        let entry = self.listing()?.find(key).cloned();
        entry.ok_or_else(|| Error::Refused("The gallery has no entry of this name.".to_owned()))
    }
}
