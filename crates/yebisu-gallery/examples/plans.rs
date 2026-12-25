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
use yebisu_gallery::place::{Entry, Index, Kind, Planner, Shelf, Shipped, text};

struct Checkouts(PathBuf);

impl Shelf for Checkouts {
    fn find(&self, repository: &str) -> Option<PathBuf> {
        let root = self.0.join(repository.replace('/', "__"));
        root.is_dir().then_some(root)
    }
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
            writeln!(
                out,
                "{}",
                json!({"key": key, "ms": ms, "plan": plan.to_json()})
            )?;
        }
    }
    for pattern in text::faults() {
        eprintln!("failed or gave up: {pattern}");
    }
    Ok(())
}
