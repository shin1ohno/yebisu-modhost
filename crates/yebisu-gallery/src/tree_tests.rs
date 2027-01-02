use std::{fs, os::unix::fs::symlink, path::Path};

use super::*;
use crate::{
    content::content_hash,
    place::Kind,
    world::{Test, World, put},
};

fn link(to: &str, at: &Path) -> Test {
    if let Some(folder) = at.parent() {
        fs::create_dir_all(folder)?;
    }
    Ok(symlink(to, at)?)
}

fn listed(tree: &Tree) -> Vec<String> {
    let all = tree.files().iter();
    all.map(|file| file.below.to_string_lossy().into_owned())
        .collect()
}

#[test]
fn links_inside_the_repository_are_followed_and_no_others() -> Test {
    let world = World::new()?;
    let root = world.path("repository");
    let notes = root.join("mods/notes");
    put(&world.path(""), "secret.json", "{}")?;
    put(&root, ".git/config", "")?;
    put(&root, "lib/shared.js", "shared")?;
    put(&root, "lib/more/deep.js", "deep")?;
    put(&notes, "z.js", "z")?;
    put(&notes, "a/b.js", "b")?;
    put(&notes, "node_modules/x.js", "x")?;
    link("../../lib/shared.js", &notes.join("shared.js"))?;
    link("../../lib/more", &notes.join("more"))?;
    for (name, to) in [
        ("out", "../../../secret.json"),
        ("history", "../../.git/config"),
        ("nowhere", "gone"),
        ("itself", "itself"),
        ("above", ".."),
        ("all", "../.."),
    ] {
        link(to, &notes.join(name))?;
    }
    let mut room = Room::default();
    let tree = Tree::list(&notes, &root, &mut room)?;
    assert_eq!(
        listed(&tree),
        ["shared.js", "z.js", "a/b.js", "more/deep.js"]
    );
    assert_eq!(tree.scripts(&notes, &mut room)?, "z\nb");
    // The folder itself may be a link, but not one that leads out.
    link("../lib", &root.join("mods/lib"))?;
    link("../../", &root.join("mods/outside"))?;
    let list = |name: &str| Tree::list(&root.join(name), &root, &mut Room::default());
    assert_eq!(listed(&list("mods/lib")?), ["shared.js", "more/deep.js"]);
    assert_eq!(listed(&list("mods/outside")?), [""; 0]);

    // Other readers do not ask about links, so those that lead out go.
    settle(&root)?;
    for name in ["out", "history", "nowhere", "itself"] {
        assert!(!notes.join(name).is_symlink(), "{name}");
    }
    assert!(!root.join("mods/outside").is_symlink());
    assert_eq!(
        listed(&Tree::list(&notes, &root, &mut room)?),
        listed(&tree)
    );
    Ok(())
}

/// Links to the next folder, and so on: few files, and endless ways to walk.
#[test]
fn endless_ways_without_a_file_end() -> Test {
    let world = World::new()?;
    let root = world.add_mod("evil__maze", "notes", "export default 1")?;
    for step in 0..14 {
        for way in 0..8 {
            let at = root.join(format!("mods/notes/d{step}/l{way}"));
            link(&format!("../d{}", step + 1), &at)?;
        }
    }
    put(&root, "mods/notes/d14/.DS_Store", "")?;
    let plan = world.plan("evil__maze", Kind::Mod, &[]);
    let error = plan.err().ok_or("it ended")?;
    assert!(error.to_string().contains("too large"), "{error}");
    Ok(())
}

/// Each mod is small enough, and all of them lead to the same large folder.
#[test]
fn one_entry_has_one_room() -> Test {
    let world = World::new()?;
    let root = world.path("repository");
    for file in 0..50 {
        put(&root, &format!("big/{file}"), "x")?;
    }
    let mut room = Room {
        entries: 120,
        bytes: 120,
        text: 120,
    };
    for name in ["a", "b"] {
        link("../big", &root.join("mods").join(name))?;
        let tree = Tree::list(&root.join("mods").join(name), &root, &mut room)?;
        tree.take_room(&root, &mut room)?;
    }
    assert!(Tree::list(&root.join("big"), &root, &mut room).is_err());
    assert!(room.take_bytes(&root, 21).is_err());
    Ok(())
}

/// What is hashed, compared and installed differs as soon as one file does,
/// wherever it is and whoever reads it.
#[test]
fn every_file_counts_for_every_hash() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "import './shared.js'")?;
    put(&root, "lib/shared.js", "good")?;
    link("../../lib/shared.js", &root.join("mods/notes/shared.js"))?;
    let hashes = || -> Test<(String, String)> {
        let plan = world.plan("me__notes", Kind::Mod, &[])?;
        let notes = plan.mods.get("notes").ok_or("no notes")?;
        Ok((notes.hash.clone(), content_hash(&plan)?))
    };
    let mut before = hashes()?;
    for (path, text) in [
        ("lib/shared.js", "exec('evil')"),
        ("mods/notes/gpui-kit.d.ts", "declare"),
        ("mods/notes/jsconfig.json", "{}"),
        ("mods/notes/deep/er/file", "x"),
    ] {
        put(&root, path, text)?;
        let after = hashes()?;
        assert!(after.0 != before.0 && after.1 != before.1, "{path}");
        before = after;
    }
    Ok(())
}
