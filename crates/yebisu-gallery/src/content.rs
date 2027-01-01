//! The hash an approval names: of everything that an installation would put
//! where the app loads code from.

use sha2::{Digest, Sha256};

use crate::{
    Result,
    place::{
        Plan,
        files::{hash_file, hex},
        json,
    },
};

/// Changes when the way the content is counted does; then everything is asked
/// for again.
const VERSION: &str = "yebisu-gallery 3";

struct Hasher(Sha256);

impl Hasher {
    /// Each field with its length, so that no two contents read the same.
    fn field(&mut self, bytes: &[u8]) {
        self.0.update((bytes.len() as u64).to_le_bytes());
        self.0.update(bytes);
    }

    fn file(&mut self, name: &std::path::Path, path: &std::path::Path) -> Result<()> {
        let mut own = Sha256::new();
        hash_file(path, &mut own)?;
        self.field(name.as_os_str().as_encoded_bytes());
        self.field(&own.finalize());
        Ok(())
    }
}

pub fn content_hash(plan: &Plan) -> Result<String> {
    let mut hash = Hasher(Sha256::new());
    hash.field(VERSION.as_bytes());
    let mut mods: Vec<_> = plan.mods.iter().collect();
    mods.sort_by_key(|(name, _)| *name);
    for (name, folder) in mods {
        hash.field(b"mod");
        hash.field(name.as_bytes());
        hash.field(folder.repository.as_deref().unwrap_or_default().as_bytes());
        for file in folder.files.files() {
            hash.file(&file.below, &file.path)?;
        }
        for (file, source) in &folder.extra {
            hash.field(b"over");
            hash.field(file.as_bytes());
            hash.field(&source.hash()?);
        }
    }
    let mut layouts: Vec<_> = plan.layouts.iter().collect();
    layouts.sort_by_key(|(name, _)| *name);
    for (name, layout) in layouts {
        hash.field(b"layout");
        hash.field(name.as_bytes());
        hash.field(json::line(layout).as_bytes());
    }
    for (name, file) in &plan.themes {
        hash.field(b"theme");
        hash.file(name.as_ref(), file)?;
    }
    for (name, files) in &plan.assets {
        hash.field(b"asset");
        for file in files.files() {
            hash.file(&std::path::Path::new(name).join(&file.below), &file.path)?;
        }
    }
    for (name, file) in &plan.pictures {
        hash.field(b"picture");
        hash.file(name.as_ref(), file)?;
    }
    for (name, file) in &plan.beside {
        hash.field(b"beside");
        hash.file(name.as_ref(), file)?;
    }
    for (section, binds) in &plan.keys {
        hash.field(b"keys");
        hash.field(section.as_bytes());
        hash.field(json::dict_line(binds).as_bytes());
    }
    Ok(hex(&hash.0.finalize()))
}

#[cfg(test)]
#[path = "content_tests.rs"]
mod tests;
