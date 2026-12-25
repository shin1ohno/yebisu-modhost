use std::{fs, os::unix::fs::symlink};

use serde_json::json;

use super::content_hash;
use crate::{
    place::Kind,
    world::{Test, World, put, put_json},
};

#[test]
fn the_hash_follows_what_would_be_installed() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    let hash = || content_hash(&world.plan("me__notes", Kind::Mod, &[])?).map_err(Into::into);
    let hash = || -> Test<String> { hash() };
    let first = hash()?;
    assert_eq!(first.len(), 64);
    assert_eq!(hash()?, first);

    // What stays out of an installation does not count.
    put(&root, "install.sh", "rm -rf /")?;
    put(&root, "mods/notes/node_modules/x.js", "1")?;
    symlink("/etc/passwd", root.join("mods/notes/leak"))?;
    assert_eq!(hash()?, first);

    // Every file of a mod does, by its text and by its name.
    put(&root, "mods/notes/main.js", "export default 2")?;
    let second = hash()?;
    assert_ne!(second, first);
    fs::rename(
        root.join("mods/notes/main.js"),
        root.join("mods/notes/link.js"),
    )?;
    assert_ne!(hash()?, second);
    put(&root, "mods/notes/main.js", "export default 1")?;
    fs::remove_file(root.join("mods/notes/link.js"))?;
    assert_eq!(hash()?, first);

    // So do keys, and a mod that another repository adds.
    put_json(
        &root,
        "keys.json",
        &json!({"global": {"cmd-9": "mod.open:notes"}}),
    )?;
    assert_ne!(hash()?, first);
    Ok(())
}
