//! A small gallery for the tests: Herdr's own files, repositories, a home.

use std::{
    error::Error,
    fs,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Value, json};
use tempfile::TempDir;

use crate::place::{Entry, Index, Kind, Plan, Planner, Shelf, Shipped};

pub type Test<T = ()> = Result<T, Box<dyn Error>>;

pub struct World {
    pub folder: TempDir,
    pub shipped: Shipped,
    pub index: Index,
}

pub fn put(root: &Path, path: &str, text: impl AsRef<[u8]>) -> Test {
    let path = root.join(path);
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    Ok(fs::write(path, text)?)
}

pub fn put_json(root: &Path, path: &str, value: &Value) -> Test {
    put(root, path, serde_json::to_string_pretty(value)?)
}

/// Every file below a folder with its text.
pub fn files(root: &Path) -> Test<Vec<(String, String)>> {
    let mut out = Vec::new();
    for file in crate::disk::files_in(root) {
        let name = file.strip_prefix(root)?.to_string_lossy().into_owned();
        out.push((name, String::from_utf8_lossy(&fs::read(file)?).into_owned()));
    }
    out.sort();
    Ok(out)
}

fn main_layout() -> Value {
    json!({"type": "row", "id": "root", "children": [
        {"type": "column", "id": "sidebar", "size": {"px": 240}, "children": [
            {"type": "block", "id": "spaces", "content": {"mod": "spaces"}}]},
        {"type": "column", "id": "work", "children": [
            {"type": "block", "id": "tabs", "size": {"px": 40}, "content": {"mod": "sheet-tabs"}},
            {"type": "row", "id": "main", "children": [
                {"type": "block", "id": "terminal", "content": {"tab": true}}]}]}]})
}

impl World {
    pub fn new() -> Test<Self> {
        let folder = tempfile::tempdir()?;
        let defaults = folder.path().join("defaults");
        put_json(&defaults, "layouts/main.json", &main_layout())?;
        for name in ["spaces", "sheet-tabs", "files", "toast"] {
            put(
                &defaults,
                &format!("mods/{name}/main.js"),
                "export default {}",
            )?;
        }
        let keys = json!({"global": {"cmd-1": "tab.select:1"}, "terminal": {}});
        for name in ["keys.json", "keys.macos.json"] {
            put_json(&defaults, name, &keys)?;
        }
        Ok(Self {
            shipped: Shipped::read(&defaults)?,
            index: Index::default(),
            folder,
        })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    /// A mod with a view that opens as an overlay.
    pub fn add_mod(&self, repository: &str, name: &str, script: &str) -> Test<PathBuf> {
        let root = self.path("repositories").join(repository);
        let about = json!({"title": name, "place": "none", "overlay": {"width": 400}});
        put(&root, &format!("mods/{name}/main.js"), script)?;
        put_json(&root, &format!("mods/{name}/mod.json"), &about)?;
        put(
            &root,
            "README.md",
            format!("# {name}\n\nA window with notes.\n"),
        )?;
        Ok(root)
    }

    pub fn plan(&self, repository: &str, kind: Kind, layouts: &[&str]) -> Test<Plan> {
        let root = self.path("repositories").join(repository);
        let layout_files: Vec<String> = layouts.iter().map(|name| (*name).to_owned()).collect();
        let planner = Planner {
            shipped: &self.shipped,
            index: &self.index,
            shelf: self,
        };
        Ok(planner.plan(Entry {
            repository,
            root: &root,
            path: "",
            kind,
            layout_files: &layout_files,
        })?)
    }
}

impl Shelf for World {
    fn find(&self, repository: &str) -> Option<PathBuf> {
        let root = self
            .path("repositories")
            .join(repository.replace('/', "__"));
        root.is_dir().then_some(root)
    }

    fn commit(&self, _: &str) -> Option<String> {
        None
    }
}

/// Makes a git repository of a folder and returns its commit.
pub fn commit(folder: &Path) -> Test<String> {
    let git = |args: &[&str]| -> Test<String> {
        let out = Command::new("git")
            .args(["-c", "user.name=t", "-c", "user.email=t@localhost"])
            .args([
                "-c",
                "commit.gpgsign=false",
                "-c",
                "init.defaultBranch=main",
            ])
            .args(args)
            .current_dir(folder)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .output()?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned().into());
        }
        Ok(String::from_utf8(out.stdout)?.trim().to_owned())
    };
    if !folder.join(".git").exists() {
        git(&["init", "--quiet"])?;
    }
    git(&["add", "--all"])?;
    git(&["commit", "--quiet", "--message", "x"])?;
    git(&["rev-parse", "HEAD"])
}
