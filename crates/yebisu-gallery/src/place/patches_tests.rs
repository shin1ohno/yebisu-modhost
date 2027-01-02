use std::fs;

use super::*;
use crate::world::{Test, World, put};

const SHIPPED: &str = "import { a } from \"herdr\";\n\nfunction row() {\n  return one;\n}\n\nfunction list() {\n  return two;\n}\n";
const PATCH: &str = "--- a/main.js\n+++ b/main.js\n@@ -7,3 +7,4 @@\n function list() {\n-  return two;\n+  more();\n+  return three;\n }\n";

fn found(world: &World, docs: &str) -> Test<(Vec<Changed>, LeftOut)> {
    let shipped = world.path("shipped");
    put(&shipped, "spaces/main.js", SHIPPED)?;
    put(&shipped, "files/main.js", "other();\n")?;
    let folders = ["spaces", "files"].map(|name| (name.to_owned(), shipped.join(name)));
    Ok(find(&Ask {
        base: &world.path("entry"),
        docs,
        shipped: &folders.into(),
        have: &BTreeSet::new(),
        lead: Some("tree"),
    }))
}

#[test]
fn a_patch_makes_a_copy_of_the_mod_it_fits() -> Test {
    let world = World::new()?;
    put(&world.path("entry"), "spaces.patch", PATCH)?;
    let docs = "`mod.clone {\"name\": \"spaces\", \"as\": \"my-spaces\"}`, then `patch -p1 < spaces.patch`";
    let (got, lost) = found(&world, docs)?;
    let [one] = got.as_slice() else {
        return Err(format!("{got:?} {lost:?}").into());
    };
    assert_eq!(
        (one.name.as_str(), one.of.as_str()),
        ("my-spaces", "spaces")
    );
    let text = one.files.get("main.js").ok_or("no text")?;
    assert_eq!(
        *text,
        SHIPPED.replace("  return two", "  more();\n  return three")
    );
    // Without a name of its own it gets one; nobody asks for it, and it is left out.
    assert_eq!(
        found(&world, "patch -p1 < spaces.patch")?.0[0].name,
        "spaces-tree"
    );
    assert_eq!(found(&world, "nothing")?, (Vec::new(), LeftOut::new()));
    Ok(())
}

#[test]
fn a_patch_for_another_herdr_is_told() -> Test {
    let world = World::new()?;
    let other = PATCH
        .replace("return two", "return 2")
        .replace("list()", "lists()");
    put(&world.path("entry"), "spaces.patch", other)?;
    let (got, lost) = found(&world, "patch -p1 < spaces.patch")?;
    assert!(got.is_empty());
    assert!(lost[0].1.contains("does not fit"), "{lost:?}");
    Ok(())
}

#[test]
fn a_patch_reaches_no_file_outside_the_mod() -> Test {
    let world = World::new()?;
    let evil = "--- /dev/null\n+++ b/../../keys.json\n@@ -0,0 +1 @@\n+evil\n";
    put(&world.path("entry"), "spaces.patch", evil)?;
    assert!(found(&world, "spaces.patch")?.0.is_empty());
    let evil = evil.replace("b/../../keys.json", "/tmp/keys.json");
    fs::write(world.path("entry/spaces.patch"), evil)?;
    assert!(found(&world, "spaces.patch")?.0.is_empty());
    Ok(())
}

#[test]
fn paths_are_seen_from_the_folder() {
    assert_eq!(from_file("lib/a.js", "../b.js"), "b.js");
    assert_eq!(from_file("a.js", "./lib/../b.js"), "b.js");
    assert_eq!(from_file("a.js", "../other/b.js"), "../other/b.js");
}
