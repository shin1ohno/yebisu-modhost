use serde_json::json;

use crate::{
    install::{Docking, Home},
    place::Kind,
    world::{Test, World, put, put_json},
};

/// A script, a helper, what an agent reads, a file beside the mods, the keys and a layout.
#[test]
fn what_is_installed_names_the_ipads_folder() -> Test {
    let world = World::new()?;
    let script = "import { a } from '../shared.js';\nexec('sh', [`${home()}/.config/herdr-app/mods/notes/a.sh`]);";
    let root = world.add_mod("me__notes", "notes", script)?;
    let helper = "#!/bin/sh\ncat \"${XDG_CONFIG_HOME:-$HOME/.config}/herdr-app/shared.json\"\n";
    put(&root, "mods/notes/a.sh", helper)?;
    put(
        &root,
        "mods/notes/SKILL.md",
        "Run ~/.config/herdr-app/mods/notes/a.sh",
    )?;
    let read_me = "Copy it to ~/.config/herdr-app/mods/";
    put(&root, "mods/notes/README.md", read_me)?;
    put(
        &root,
        "mods/shared.js",
        "export const a = '.config/herdr-app/x';",
    )?;
    let command = "exec sh \"$HOME/.config/herdr-app/mods/notes/a.sh\"";
    put_json(
        &root,
        "keys.json",
        &json!({"global": {"cmd-9": {"run": command}}}),
    )?;
    let layout = json!({"type": "row", "id": "root", "children": [
        {"type": "block", "id": "a", "content": {"mod": "notes", "props": {"run": command}}}]});
    put_json(&root, "layouts/mine.json", &layout)?;
    let plan = world.plan("me__notes", Kind::Layout, &["layouts/mine.json"])?;

    let home = Home::new(world.path("home/.config/yebisu/herdr-app"));
    home.install(&plan, &world.shipped, Docking::Never)?;
    let read = |name: &str| std::fs::read_to_string(home.path().join(name));
    for name in [
        "mods/notes/main.js",
        "mods/notes/a.sh",
        "mods/notes/SKILL.md",
        "mods/shared.js",
        "keys.json",
        "layouts/mine.json",
    ] {
        let text = read(name).map_err(|error| format!("{name}: {error}"))?;
        assert!(text.contains("/yebisu/herdr-app/"), "{name}: {text}");
    }
    assert_eq!(read("mods/notes/README.md")?, read_me);
    // The same once more: nothing of it is in the way.
    let record = home.install(&plan, &world.shipped, Docking::Never)?;
    assert!(
        record.assets.contains(&"mods/shared.js".to_owned()),
        "{record:?}"
    );
    home.remove(&plan.id)?;
    assert!(!home.path().join("mods/shared.js").exists());
    Ok(())
}

/// Two entries bring the same file beside their mods.
#[test]
fn a_file_of_two_entries_is_the_same_as_it_is_installed() -> Test {
    let world = World::new()?;
    let home = Home::new(world.path("home/.config/yebisu/herdr-app"));
    for repository in ["me__one", "me__two"] {
        let name = repository.trim_start_matches("me__");
        let script = format!("import {{ a }} from '../shared.js'; export default a('{name}');");
        let root = world.add_mod(repository, name, &script)?;
        put(
            &root,
            "mods/shared.js",
            "export const a = '.config/herdr-app/x';",
        )?;
        let plan = world.plan(repository, Kind::Mod, &[])?;
        home.install(&plan, &world.shipped, Docking::Never)?;
    }
    assert!(home.path().join("mods/two/main.js").exists());
    Ok(())
}
