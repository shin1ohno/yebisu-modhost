//! A host for the tests: a home, a gallery made up here, and the parts of the
//! resident program with a stand-in for the window.

#![allow(dead_code)]

pub mod client;
pub mod steps;
pub mod window;

use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};

use serde_json::{Value, json};
use tempfile::TempDir;

use client::{Client, Test};

pub struct Host {
    pub folder: TempDir,
    entries: Vec<Entry>,
    epoch: u32,
}

struct Entry {
    repository: String,
    kind: &'static str,
    name: String,
    layouts: Vec<String>,
}

pub fn put(path: &Path, text: &str) -> Test {
    if let Some(folder) = path.parent() {
        fs::create_dir_all(folder)?;
    }
    Ok(fs::write(path, text)?)
}

fn git(folder: &Path, args: &[&str]) -> Test<String> {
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
}

impl Host {
    pub fn new() -> Test<Self> {
        // Not the system's folder for these: on macOS it is so long that the
        // sockets below it would have paths that are too long.
        let folder = tempfile::Builder::new()
            .prefix("yebisu")
            .tempdir_in("/tmp")?;
        let host = Self {
            folder,
            entries: Vec::new(),
            epoch: 0,
        };
        // The window is this test program again, see `window_program`.
        let own = std::env::current_exe()?;
        let script = format!(
            "#!/bin/sh\ncase \"$1\" in\n--version) echo 'herdr-app 0.1.21';;\n'') exec '{}' --exact window_program --ignored;;\n*) exit 9;;\nesac\n",
            own.display()
        );
        let program = host.path("parts/yebisu-window");
        put(&program, &script)?;
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
        fs::create_dir_all(host.path("parts/shims"))?;
        let main = json!({"type": "row", "id": "root", "children": [
            {"type": "block", "id": "terminal", "content": {"tab": true}}]});
        put(
            &host.path("parts/defaults/layouts/main.json"),
            &main.to_string(),
        )?;
        put(
            &host.path("parts/defaults/mods/files/main.js"),
            "export default {}",
        )?;
        for keys in ["keys.json", "keys.macos.json"] {
            put(
                &host.path(&format!("parts/defaults/{keys}")),
                "{\"global\": {}}",
            )?;
        }
        fs::create_dir_all(host.path("home"))?;
        host.write_index()?;
        Ok(host)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    pub fn app(&self, name: &str) -> PathBuf {
        self.path("home/.config/yebisu/herdr-app").join(name)
    }

    pub fn state(&self, name: &str) -> PathBuf {
        self.path("home/.local/state/yebisu-modhost").join(name)
    }

    /// The folders of all versions of entries that were built here.
    pub fn versions(&self) -> Vec<PathBuf> {
        let folders = |path: PathBuf| {
            let all = fs::read_dir(path).into_iter().flatten().flatten();
            all.map(|one| one.path()).filter(|path| path.is_dir())
        };
        let all = folders(self.state("setups")).flat_map(folders);
        all.filter(|path| path.join("home").is_dir()).collect()
    }

    /// Adds an entry, or a new commit to it, and returns its key.
    pub fn publish(
        &mut self,
        kind: &'static str,
        repository: &str,
        files: &[(&str, &str)],
    ) -> Test<String> {
        let root = self.path("repositories").join(repository);
        for (name, text) in files {
            put(&root.join(name), text)?;
        }
        if !root.join(".git").exists() {
            git(&root, &["init", "--quiet"])?;
        }
        git(&root, &["add", "--all"])?;
        git(&root, &["commit", "--quiet", "--message", "x"])?;
        let is_same = |entry: &Entry| entry.kind == kind && entry.repository == repository;
        if !self.entries.iter().any(is_same) {
            let layouts = files.iter().map(|(name, _)| (*name).to_owned());
            self.entries.push(Entry {
                repository: repository.to_owned(),
                kind,
                name: repository.rsplit('/').next().unwrap_or_default().to_owned(),
                layouts: layouts
                    .filter(|name| name.starts_with("layouts/"))
                    .collect(),
            });
        }
        self.write_index()?;
        Ok(format!("{kind}:{repository}/"))
    }

    fn write_index(&self) -> Test {
        for kind in ["layouts", "mods"] {
            let mut rows = Vec::new();
            for entry in self.entries.iter().filter(|entry| entry.kind == kind) {
                let root = self.path("repositories").join(&entry.repository);
                rows.push(json!({
                    "fullName": entry.repository, "path": "", "name": entry.name,
                    "headCommit": git(&root, &["rev-parse", "HEAD"])?,
                    "blurb": format!("About {}.", entry.name), "stars": 3,
                    "layoutFiles": entry.layouts, "modNames": [],
                }));
            }
            // An index without entries is refused, so there is always one.
            rows.push(json!({
                "fullName": "nobody/nothing", "path": kind, "name": format!("No {kind}"),
                "headCommit": "0".repeat(40), "blurb": "", "stars": 0,
            }));
            let index: Value = json!({"schemaVersion": 1, "generatedAt": "2026-12-25", kind: rows});
            put(
                &self.path(&format!("gallery/{kind}/index.json")),
                &index.to_string(),
            )?;
        }
        Ok(())
    }

    /// As if an hour had passed since the index was asked for.
    pub fn forget_index(&self) -> Test {
        Ok(fs::remove_file(self.state("index/state.json"))?)
    }

    /// From now on the window takes three seconds to start.
    pub fn slow_down(&self) -> Test {
        let program = self.path("parts/yebisu-window");
        let script = fs::read_to_string(&program)?;
        let slow = script.replace("'') exec", "'') sleep 3; exec");
        if slow == script {
            return Err("the script of the window is another one".into());
        }
        Ok(fs::write(program, slow)?)
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_yebisu-serve"));
        command
            .args(args)
            .env_clear()
            .env("PATH", std::env::var_os("PATH").unwrap_or_default())
            .env("HOME", self.path("home"))
            .env("SHELL", "/bin/sh")
            .env("LANG", "C.UTF-8")
            .env("YEBISU_PARTS", self.path("parts"))
            .env("YEBISU_GALLERY", self.path("gallery"))
            .env("YEBISU_REPOSITORIES", self.path("repositories"));
        command
    }

    pub fn attach(&mut self) -> Test<Client> {
        self.epoch += 1;
        Client::attach(self.command(&["attach", "--proto", "2"]), self.epoch)
    }

    /// What the running program says about itself, or nothing if none runs.
    pub fn status(&self) -> Test<Option<Value>> {
        let out = self.command(&["status"]).output()?;
        if !out.status.success() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_slice(&out.stdout)?))
    }

    pub fn log(&self) -> String {
        fs::read_to_string(self.state("serve.log")).unwrap_or_default()
    }

    /// The names of all files in the app home that an installation could add.
    pub fn app_files(&self) -> Test<Vec<String>> {
        let mut out = Vec::new();
        let mut open = vec![self.app("")];
        while let Some(folder) = open.pop() {
            for entry in fs::read_dir(&folder)? {
                let path = entry?.path();
                if path.is_dir() {
                    open.push(path);
                } else {
                    out.push(path.strip_prefix(self.app(""))?.display().to_string());
                }
            }
        }
        out.retain(|name| !name.ends_with(".sock") && name != ".gallery.json");
        out.sort();
        Ok(out)
    }
}

impl Drop for Host {
    fn drop(&mut self) {
        // Returns when it has ended; nothing if none runs.
        let _ = self.command(&["stop"]).output();
    }
}
