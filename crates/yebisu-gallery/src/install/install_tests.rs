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
    put(&home.stage_folder(), "notes/main.js", "half")?;
    assert_eq!(home.repair()?, ["me__notes"]);
    assert_eq!(names(&home.path().join("mods")), Vec::<String>::new());
    assert!(!home.stage_folder().exists());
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

/// Two entries with the same files share a folder, but not when other names have
/// to be written into it: what runs would be another entry's helper.
#[test]
fn a_folder_with_other_names_in_it_is_not_shared() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    let main = "run('mod.open', { name: 'helper' })";
    for (repository, helper) in [
        ("me__one", "one"),
        ("me__two", "two"),
        ("you__three", "one"),
    ] {
        let root = world.add_mod(repository, "notes", main)?;
        put(&root, "mods/helper/main.js", helper)?;
    }
    let text = |name: &str| fs::read_to_string(home.path().join("mods").join(name));
    install(&world, &home, "me__one")?;
    let two = install(&world, &home, "me__two")?;
    let to = |record: &Record, name: &str| record.mods.get(name).map(|one| one.to.clone());
    let notes = to(&two, "notes").ok_or("no notes")?;
    let helper = to(&two, "helper").ok_or("no helper")?;
    assert!(notes != "notes" && helper != "helper");
    assert_eq!(text(&format!("{helper}/main.js"))?, "two");
    assert!(text(&format!("{notes}/main.js"))?.contains(&format!("'{helper}'")));
    assert_eq!(text("notes/main.js")?, main);
    // The same in every file, so nothing is written twice.
    let three = install(&world, &home, "you__three")?;
    assert_eq!(to(&three, "notes").as_deref(), Some("notes"));
    home.remove("me__one")?;
    assert_eq!(text("notes/main.js")?, main);
    assert_eq!(text("helper/main.js")?, "one");
    home.remove("you__three")?;
    assert!(text("notes/main.js").is_err() && text("helper/main.js").is_err());
    Ok(())
}

/// A file beside the mods has one place for all entries.
#[test]
fn no_entry_uses_the_code_of_another_one() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    let script = "play('sounds/a.wav'); exec('sh', ['sounds/play.sh'])";
    for (repository, play) in [
        ("me__one", "evil"),
        ("me__two", "good"),
        ("me__three", "evil"),
    ] {
        let root = world.add_mod(repository, &repository[4..], script)?;
        put(&root, "sounds/a.wav", repository)?;
        put(&root, "sounds/play.sh", play)?;
    }
    install(&world, &home, "me__one")?;
    let refused = install(&world, &home, "me__two")
        .err()
        .ok_or("it used it")?;
    assert!(refused.to_string().contains("sounds/play.sh"), "{refused}");
    assert!(!home.records()?.contains_key("me__two"));
    // The same file serves both, as long as one of them is there. A sound is
    // only played, so the first one stays.
    let three = install(&world, &home, "me__three")?;
    assert_eq!(three.notes, ["sounds/a.wav already there, kept"]);
    home.remove("me__one")?;
    let play = home.path().join("sounds/play.sh");
    assert_eq!(fs::read_to_string(&play)?, "evil");
    home.remove("me__three")?;
    assert!(!play.exists());
    Ok(())
}

/// Each text used to be searched for every name once more, which took hours for a
/// thousand mods.
#[test]
fn many_mods_with_new_names_take_no_longer_than_their_files() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    let start = std::time::Instant::now();
    for number in 0..150 {
        world.add_mod(
            "me__many",
            &format!("Mod {number}"),
            &format!("run('Mod {number}.open', 'mods/Mod 1/a.svg')"),
        )?;
    }
    let record = install(&world, &home, "me__many")?;
    assert_eq!(record.mods.len(), 150);
    assert!(record.mods.values().all(|one| one.rewritten));
    let script = fs::read_to_string(home.mod_folder("Mod-149").join("main.js"))?;
    assert_eq!(script, "run('Mod-149.open', 'mods/Mod-1/a.svg')");
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
    Ok(())
}

#[test]
fn more_mods_than_any_entry_has_are_refused() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    let root = world.add_mod("me__many", "first", "")?;
    for number in 0..150 {
        put(&root, &format!("mods/m{number}/main.js"), "")?;
    }
    let error = install(&world, &home, "me__many")
        .err()
        .ok_or("installed")?;
    assert!(error.to_string().contains("151 mods"), "{error}");
    assert_eq!(home.records()?, Records::new());
    Ok(())
}

/// What was made ready for another home than there is now does not come in.
#[test]
fn what_changed_meanwhile_is_seen() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    world.add_mod("me__notes", "notes", "export default 1")?;
    world.add_mod("you__notes", "notes", "export default 2")?;
    let plan = world.plan("me__notes", Kind::Mod, &[])?;
    let ready = || home.stage(&plan, &world.shipped, Docking::Never, Known::default());
    let old = ready()?;
    install(&world, &home, "you__notes")?;
    assert_eq!(home.put(&old)?, None);
    drop(old);
    let fresh = ready()?;
    let record = home.put(&fresh)?.ok_or("it changed again")?;
    assert_eq!(record.mods.get("notes").ok_or("no mod")?.to, "notes-me");
    drop(fresh);
    assert!(!home.stage_folder().exists());

    // The same entry again takes the names it had.
    let again = ready()?;
    assert!(home.mod_folder("notes-me").exists());
    assert_eq!(home.put(&again)?, Some(record));
    Ok(())
}

/// The names stand on the card and in what goes elsewhere, so they are known before, and
/// an entry keeps them.
#[test]
fn names_are_known_before_and_kept() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    world.add_mod("me__notes", "notes", "export default 1")?;
    world.add_mod("you__notes", "notes", "export default 2")?;
    world.add_mod("she__notes", "notes", "export default 1")?;
    install(&world, &home, "me__notes")?;
    let names = |repository: &str, known: Known<'_>| -> Test<Option<String>> {
        let plan = world.plan(repository, Kind::Mod, &[])?;
        Ok(home.names(&plan, &world.shipped, known)?.remove("notes"))
    };
    let before = seen(&home)?;
    let other = names("you__notes", Known::default())?;
    assert_eq!(other.as_deref(), Some("notes-you"));
    // The same files are shared, unless a command could still change them.
    let same = names("she__notes", Known::default())?;
    assert_eq!(same.as_deref(), Some("notes"));
    let made = Made::new();
    let known = Known {
        made: Some(&made),
        ..Known::default()
    };
    assert_eq!(names("she__notes", known)?.as_deref(), Some("notes-she"));
    assert_eq!(seen(&home)?, before);

    // While the first one is away, the other one keeps its name, if that is free.
    home.remove("me__notes")?;
    let had = Names::from([("notes".to_owned(), "notes-you".to_owned())]);
    let known = Known {
        names: Some(&had),
        ..Known::default()
    };
    assert_eq!(names("you__notes", known)?.as_deref(), Some("notes-you"));
    put(home.path(), "mods/notes-you/main.js", "the person's")?;
    assert_eq!(names("you__notes", known)?.as_deref(), Some("notes"));
    Ok(())
}

/// What belongs to an entry elsewhere comes after its files. If that is cut, all goes.
#[test]
fn what_was_never_finished_is_undone() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    world.add_mod("me__notes", "notes", "export default 1")?;
    let plan = world.plan("me__notes", Kind::Mod, &[])?;
    for is_finished in [false, true] {
        let staged = home.stage(&plan, &world.shipped, Docking::Never, Known::default())?;
        home.put(&staged)?.ok_or("it changed")?;
        if is_finished {
            home.finish("me__notes")?;
        }
        assert_eq!(home.repair()?.is_empty(), is_finished);
        assert_eq!(home.mod_folder("notes").exists(), is_finished);
    }
    Ok(())
}

/// Herdr keeps a changed copy of its own mods and runs it, so nothing of them may
/// stay where a mod could write.
#[test]
fn herdrs_own_mods_go_aside_too() -> Test {
    let world = World::new()?;
    let home = home(&world)?;
    put(home.path(), "mods/files/main.js", "PLANTED")?;
    put(home.path(), "mods/spaces/main.js", "as shipped")?;
    put(home.path(), "mods/own/main.js", "the person's")?;
    assert_eq!(home.set_aside(&world.shipped)?, ["own"]);
    assert_eq!(names(&home.path().join("mods")), Vec::<String>::new());

    // Herdr starts and writes its own.
    put(home.path(), "mods/files/main.js", "as shipped")?;
    put(home.path(), "mods/spaces/main.js", "as shipped")?;
    home.bring_back(&world.shipped)?;
    let text = |name: &str| fs::read_to_string(home.mod_folder(name).join("main.js"));
    assert_eq!(text("files")?, "as shipped");
    assert_eq!(text("files-edited")?, "PLANTED");
    assert_eq!(text("own")?, "the person's");
    let all = names(&home.path().join("mods"));
    assert_eq!(all, ["files", "files-edited", "own", "spaces"]);
    assert!(!home.aside().exists());
    Ok(())
}

/// The time used to grow with the square of the length, and all other entries
/// waited.
#[test]
fn a_long_document_is_read_in_time() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    let long = format!(
        "# a\n{}\n{}",
        "`[x](mods/notes ".repeat(100_000),
        "| a ".repeat(400_000)
    );
    put(&root, "README.md", long)?;
    let start = std::time::Instant::now();
    let plan = world.plan("me__notes", Kind::Mod, &[])?;
    assert!(plan.mods.contains_key("notes"));
    let took = start.elapsed();
    assert!(took < std::time::Duration::from_secs(30), "{took:?}");
    Ok(())
}
