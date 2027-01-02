//! Plans every entry of an index from a folder of checkouts, one JSON line each.
//! For comparing the rules with another version of them; runs nothing.
//!
//! `plans <layouts.json> <mods.json> <folder with owner__repository> <herdr-app's defaults> <mods index> [key ...]`

use std::{
    io::Write,
    path::{Path, PathBuf},
    time::Instant,
};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use yebisu_gallery::{
    install::{Docking, Home},
    place::{Entry, Index, Kind, Plan, Planner, Shelf, Shipped, text},
    setup,
};

struct Checkouts(PathBuf);

impl Shelf for Checkouts {
    fn find(&self, repository: &str) -> Option<PathBuf> {
        let root = self.0.join(repository.replace('/', "__"));
        root.is_dir().then_some(root)
    }

    fn commit(&self, repository: &str) -> Option<String> {
        let git = self.find(repository)?.join(".git");
        let read = |path: &str| {
            Some(
                std::fs::read_to_string(git.join(path))
                    .ok()?
                    .trim()
                    .to_owned(),
            )
        };
        let head = read("HEAD")?;
        match head.strip_prefix("ref: ") {
            Some(name) => read(name),
            None => Some(head),
        }
    }
}

/// The order of keys says nothing, and 900 is 900.0.
fn sorted(value: Value) -> Value {
    match value {
        Value::Object(dict) => {
            let mut all: Vec<(String, Value)> = dict.into_iter().collect();
            all.sort_by(|one, other| one.0.cmp(&other.0));
            all.into_iter()
                .map(|(key, value)| (key, sorted(value)))
                .collect()
        }
        Value::Array(list) => list.into_iter().map(sorted).collect(),
        Value::Number(number) => number.as_f64().into(),
        other => other,
    }
}

/// Every file that an installation into an empty app home makes, by its hash, and
/// the record.
fn installed(
    home: &Path,
    plan: &Plan,
    shipped: &Shipped,
) -> Result<Value, Box<dyn std::error::Error>> {
    let app = Home::new(home);
    let record = app.install(plan, shipped, Docking::Own)?;
    let mut files = serde_json::Map::new();
    let mut open = vec![home.to_owned()];
    while let Some(folder) = open.pop() {
        for entry in std::fs::read_dir(folder)? {
            let path = entry?.path();
            if path.is_dir() {
                open.push(path);
                continue;
            }
            let bytes = std::fs::read(&path)?;
            let text = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
            let text: Option<Value> = serde_json::from_slice(text).ok();
            let bytes = text.map_or(bytes, |value| sorted(value).to_string().into_bytes());
            let name = path.strip_prefix(home)?.to_string_lossy().into_owned();
            let hash: String = Sha256::digest(&bytes)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect();
            // With `TEXTS` what is JSON is shown instead.
            let text = std::env::var_os("TEXTS").map(|_| String::from_utf8_lossy(&bytes));
            let text = text.filter(|_| name.ends_with(".json"));
            let shown = text.map_or(hash, |text| text.into_owned());
            files.insert(name, shown.into());
        }
    }
    files.shift_remove(".gallery.json");
    std::fs::remove_dir_all(home)?;
    std::fs::create_dir_all(home)?;
    Ok(json!({"files": files, "record": record}))
}

fn read(path: &str) -> Result<Value, Box<dyn std::error::Error>> {
    Ok(serde_json::from_slice(&std::fs::read(path)?)?)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let [layouts, mods, checkouts, defaults, index, keys @ ..] = arguments.as_slice() else {
        return Err("plans <layouts.json> <mods.json> <checkouts> <defaults> <mods index>".into());
    };
    let shelf = Checkouts(checkouts.into());
    let shipped = Shipped::read(Path::new(defaults))?;
    let index = Index::from_json(&read(index)?);
    let planner = Planner {
        shipped: &shipped,
        index: &index,
        shelf: &shelf,
    };
    // With `SETUP` it tells what each entry needs beside its files.
    // With `INSTALL` every entry goes into this folder, alone.
    let home = std::env::var_os("INSTALL").map(PathBuf::from);
    let mut out = std::io::stdout().lock();
    for (file, list, kind) in [
        (layouts, "layouts", Kind::Layout),
        (mods, "mods", Kind::Mod),
    ] {
        let entries = read(file)?;
        for entry in entries[list].as_array().into_iter().flatten() {
            let word = |key: &str| entry[key].as_str().unwrap_or_default();
            let repository = word("fullName").to_lowercase().replace('/', "__");
            let key = format!(
                "{list}:{}/{}",
                word("fullName").to_lowercase(),
                word("path")
            );
            if !keys.is_empty() && !keys.contains(&key) {
                continue;
            }
            let files = entry["layoutFiles"].as_array().into_iter().flatten();
            let files: Vec<String> = files
                .filter_map(|file| Some(file.as_str()?.to_owned()))
                .collect();
            let root = shelf.0.join(&repository);
            let start = Instant::now();
            let plan = planner.plan(Entry {
                repository: &repository,
                root: &root,
                path: word("path"),
                kind,
                layout_files: &files,
            })?;
            let ms = start.elapsed().as_millis() as u64;
            let mut line = json!({"key": key, "ms": ms, "plan": plan.to_json()});
            if std::env::var_os("SETUP").is_some() {
                let found = setup::find(&plan, &root, word("fullName"));
                line = json!({"key": key, "setup": found});
            }
            if let Some(home) = &home {
                line = json!({"key": key, "installed": installed(home, &plan, &shipped)?});
            }
            writeln!(out, "{line}")?;
        }
    }
    for pattern in text::faults() {
        eprintln!("failed or gave up: {pattern}");
    }
    Ok(())
}
