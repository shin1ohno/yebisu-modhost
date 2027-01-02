use std::os::unix::fs::symlink;

use super::*;
use crate::world::{Test, World, put};

fn completed(world: &World, docs: &str) -> Completed {
    let root = world.path("entry");
    let folder = root.join("mods/notes");
    let mut files = Files::new();
    for part in walk(&folder, &|_, _| true) {
        for file in part.files {
            let path = part.path.join(file);
            files.insert(below(&path, &folder), Source::File(path));
        }
    }
    complete(
        &Ask {
            name: "notes",
            folder: &folder,
            root: &root,
            base: &root,
            docs,
            shipped: &world.path("shipped"),
        },
        files,
    )
}

fn added(completed: &Completed) -> Vec<(&str, &str)> {
    let all = completed.added.iter();
    all.map(|(file, _, place)| (file.as_str(), place.as_str()))
        .collect()
}

#[test]
fn files_that_an_install_step_puts_there_are_found() -> Test {
    let world = World::new()?;
    let root = world.path("entry");
    let main = "import './vendor/a.js';\nimport { x } from './lib/b.js';\nimport \"./tabs-base.js\";\n// import './no.js';\nimport './gone.js';";
    put(&root, "mods/notes/main.js", main)?;
    // A release folder; a shared one; one of Herdr's own; a file it imports in turn.
    put(&root, "release/notes/vendor/a.js", "import './c.js'")?;
    put(&root, "release/notes/vendor/c.js", "")?;
    put(&root, "shared/lib/b.js", "")?;
    put(&world.path("shipped"), "tabs/main.js", "")?;
    let completed = completed(&world, "");
    assert_eq!(
        added(&completed),
        [
            ("lib/b.js", "shared/lib/b.js"),
            ("tabs-base.js", "Herdr's tabs/main.js"),
            ("vendor/a.js", "release/notes/vendor/a.js"),
            ("vendor/c.js", "release/notes/vendor/c.js"),
        ]
    );
    let missing: Vec<&String> = completed.missing.keys().collect();
    assert_eq!(missing, ["gone.js"]);
    Ok(())
}

#[test]
fn several_different_files_are_no_answer() -> Test {
    let world = World::new()?;
    let root = world.path("entry");
    put(&root, "mods/notes/main.js", "import './part.js'")?;
    put(&root, "one/part.js", "1")?;
    put(&root, "two/part.js", "2")?;
    let completed = completed(&world, "");
    assert_eq!(added(&completed), []);
    let why = completed.missing.get("part.js").ok_or("found")?;
    assert!(why.contains("several"), "{why}");
    Ok(())
}

#[test]
fn nothing_outside_the_repository_is_taken() -> Test {
    let world = World::new()?;
    let root = world.path("entry");
    put(&world.path("home"), "secret.js", "SECRET")?;
    let main = "import './secret.js'; import '../shared.js'; import '../../../home/secret.js'";
    put(&root, "mods/notes/main.js", main)?;
    put(&root, "mods/shared.js", "")?;
    fs::create_dir_all(root.join("lib"))?;
    symlink(world.path("home/secret.js"), root.join("lib/secret.js"))?;
    let completed = completed(&world, "");
    assert_eq!(added(&completed), []);
    let beside: Vec<&String> = completed.beside.keys().collect();
    assert_eq!(beside, ["shared.js"]);
    assert_eq!(completed.missing.len(), 2, "{completed:?}");
    Ok(())
}
