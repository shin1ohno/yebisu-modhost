use std::os::unix::fs::symlink;

use serde_json::json;

use super::*;
use crate::{
    place::Kind,
    world::{Test, World, files, put, put_json},
};

fn home(world: &World) -> Test<Home> {
    let home = world.path("home");
    fs::create_dir_all(&home)?;
    let keys = json!({"global": {"cmd-1": "tab.select:1"}, "terminal": {}});
    put_json(&home, "keys.json", &keys)?;
    Ok(Home::new(home))
}

fn install(world: &World, home: &Home, repository: &str) -> Test<Record> {
    let plan = world.plan(repository, Kind::Mod, &[])?;
    Ok(home.install(&plan, &world.shipped, Docking::Never)?)
}

/// The home as the person sees it; the list of what is installed is ours.
fn seen(home: &Home) -> Test<Vec<(String, String)>> {
    let all = files(home.path())?.into_iter();
    let own = |name: &str| name.starts_with(".gallery");
    let same = |text: &str| -> String { text.split_whitespace().collect() };
    Ok(all
        .filter(|(name, _)| !own(name))
        .map(|(name, text)| (name, same(&text)))
        .collect())
}

#[test]
fn removing_undoes_everything() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    let root = world.add_mod(
        "me__notes",
        "notes",
        "import './icons/x.svg'; 'backgrounds/a.png'",
    )?;
    put_json(
        &root,
        "keys.json",
        &json!({"global": {"cmd-9": "mod.open:notes"}}),
    )?;
    put(&root, "backgrounds/a.png", [0, 159, 146, 150])?;
    put_json(&root, "themes/night.json", &json!({"canvas": "#000"}))?;
    symlink("/etc/passwd", root.join("mods/notes/leak"))?;
    let before = seen(&home)?;

    let record = install(&world, &home, "me__notes")?;
    assert!(!record.pending);
    assert_eq!(
        record.entries.first().map(|way| way.open.as_str()),
        Some("mod.open")
    );
    let names: Vec<String> = seen(&home)?.into_iter().map(|(name, _)| name).collect();
    for name in [
        "mods/notes/main.js",
        "themes/night.json",
        "backgrounds/a.png",
    ] {
        assert!(names.iter().any(|other| other == name), "{name}: {names:?}");
    }
    assert!(!names.iter().any(|name| name.contains("leak")), "{names:?}");
    assert!(fs::read_to_string(home.path().join("keys.json"))?.contains("cmd-9"));

    // What the mod kept is the person's.
    assert_eq!(home.data("notes"), None);
    put(home.path(), "data/notes/notes.json", "{}")?;
    assert_eq!(home.data("notes"), Some(home.path().join("data/notes")));
    assert_eq!(home.remove("me__notes")?, Some(record));
    let mut after = seen(&home)?;
    after.retain(|(name, _)| !name.starts_with("data/"));
    assert_eq!(after, before);
    assert!(home.records()?.is_empty() && !home.path().join(".gallery.json").exists());
    assert_eq!(home.remove("me__notes")?, None);
    Ok(())
}

#[test]
fn a_taken_name_gets_the_owners() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    world.add_mod("me__notes", "notes", "run('mod.open', { name: 'notes' })")?;
    world.add_mod(
        "you__notes",
        "notes",
        "run('mod.open', { name: 'notes' }); 'mods/notes/a.svg'",
    )?;
    world.add_mod("she__files", "files", "export default 1")?;
    install(&world, &home, "me__notes")?;
    install(&world, &home, "you__notes")?;
    install(&world, &home, "she__files")?;
    let script = |name: &str| fs::read_to_string(home.mod_folder(name).join("main.js"));
    assert_eq!(script("notes")?, "run('mod.open', { name: 'notes' })");
    assert_eq!(
        script("notes-you")?,
        "run('mod.open', { name: 'notes-you' }); 'mods/notes-you/a.svg'"
    );
    // A shipped name is taken too, though no folder has it.
    assert_eq!(script("files-she")?, "export default 1");
    home.remove("me__notes")?;
    assert!(script("notes").is_err() && script("notes-you").is_ok());
    Ok(())
}

#[test]
fn the_same_mod_of_two_entries_goes_with_the_last() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    for repository in ["me__one", "me__two"] {
        world.add_mod(repository, "notes", "export default 1")?;
        install(&world, &home, repository)?;
    }
    assert_eq!(names(&home.path().join("mods")), ["notes"]);
    home.remove("me__one")?;
    assert_eq!(names(&home.path().join("mods")), ["notes"]);
    home.remove("me__two")?;
    assert_eq!(names(&home.path().join("mods")), Vec::<String>::new());
    Ok(())
}

#[test]
fn an_update_takes_the_place_of_the_old_files() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    put(&root, "mods/notes/old.js", "1")?;
    install(&world, &home, "me__notes")?;
    fs::remove_file(root.join("mods/notes/old.js"))?;
    put(&root, "mods/notes/main.js", "export default 2")?;
    install(&world, &home, "me__notes")?;
    assert_eq!(names(&home.mod_folder("notes")), ["main.js", "mod.json"]);
    assert_eq!(home.records()?.len(), 1);
    Ok(())
}

#[test]
fn an_installation_cut_short_is_undone() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    world.add_mod("me__notes", "notes", "export default 1")?;
    install(&world, &home, "me__notes")?;
    let mut records = home.records()?;
    records
        .entry("me__notes".to_owned())
        .and_modify(|record| record.pending = true);
    home.keep(&records)?;
    put(&home.stage(), "notes/main.js", "half")?;
    assert_eq!(home.repair()?, ["me__notes"]);
    assert_eq!(names(&home.path().join("mods")), Vec::<String>::new());
    assert!(!home.stage().exists());
    assert_eq!(home.repair()?, Vec::<String>::new());
    Ok(())
}

#[test]
fn a_layout_comes_with_its_mods_and_never_over_a_shipped_name() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    let root = world.add_mod("me__cozy", "bar", "export default 1")?;
    let layout = json!({"type": "column", "children": [
        {"type": "block", "id": "bar", "content": {"mod": "bar"}},
        {"type": "block", "id": "lost", "content": {"mod": "nobody-has-it"}},
        {"type": "block", "id": "terminal", "content": {"tab": true}}]});
    put_json(&root, "layouts/main.json", &layout)?;
    let plan = world.plan("me__cozy", Kind::Layout, &["layouts/main.json"])?;
    let record = home.install(&plan, &world.shipped, Docking::Never)?;
    assert_eq!(
        record.layouts.get("main").map(String::as_str),
        Some("main-me")
    );
    let way = record.entries.first().ok_or("no way in")?;
    assert_eq!(
        (way.open.as_str(), way.args.get("name")),
        ("layout.switch", Some(&json!("main-me")))
    );
    let written = fs::read_to_string(home.layout_file("main-me"))?;
    assert!(
        written.contains("\"bar\"") && !written.contains("nobody"),
        "{written}"
    );
    assert!(
        record
            .notes
            .iter()
            .any(|note| note.contains("nobody-has-it"))
    );
    Ok(())
}
