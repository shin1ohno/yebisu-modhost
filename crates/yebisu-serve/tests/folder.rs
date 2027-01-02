//! Herdr's folder for the iPad is another one than everybody knows. What an entry writes
//! and starts has to find it all the same, from wherever it is started.

mod support;

use std::{
    fs,
    process::Command,
    time::{Duration, Instant},
};

use support::{
    Host,
    client::Test,
    put,
    steps::{RUNS, adds, approve, bring, entry, install, read, remove},
};

/// The stand-in. `yebisu-window` of the test host is a script that runs it.
#[test]
#[ignore = "is a program of the other tests"]
fn window_program() {
    if std::env::var_os("YEBISU_REMOTE").is_some()
        && let Err(error) = support::window::run()
    {
        eprintln!("the stand-in failed: {error}");
        std::process::exit(9);
    }
}

/// Makes the program of the window say which folder it is asked for.
fn answers(host: &Host) -> Test {
    let program = host.path("parts/yebisu-window");
    let script = fs::read_to_string(&program)?;
    let asked = "do) echo \"asked $HERDR_APP_HOME for $2\"; test -S \"$HERDR_APP_HOME/herdr-app.sock\" || { echo 'no Herdr window' >&2; exit 1; };;\n*) exit 9";
    Ok(fs::write(&program, script.replace("*) exit 9", asked))?)
}

/// As a terminal of the desktop app runs a command: with Herdr's folder of that.
fn in_a_terminal(host: &Host, command: &str) -> Test<(String, bool)> {
    let start = Instant::now();
    let out = Command::new("sh")
        .args(["-c", command])
        .env_clear()
        .env("HOME", host.path("home"))
        .env("HERDR_APP_HOME", host.path("home/.config/herdr-app"))
        .env("PATH", "/usr/local/bin:/usr/bin:/bin")
        .output()?;
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{command} took long"
    );
    let said = [out.stdout, out.stderr].concat();
    Ok((String::from_utf8(said)?, out.status.success()))
}

fn settings(host: &Host) -> Test<serde_json::Value> {
    let text = fs::read_to_string(host.path("home/.claude/settings.json"))?;
    Ok(serde_json::from_str(&text)?)
}

fn command_at(value: &serde_json::Value, path: &str) -> Test<String> {
    let command = value.pointer(path).and_then(serde_json::Value::as_str);
    Ok(command
        .ok_or_else(|| format!("no {path} in {value:#}"))?
        .to_owned())
}

const ASKS: &str = "#!/bin/sh\nherdr-app do notes.open\ncat \"${HERDR_APP_HOME:-$HOME/.config/herdr-app}/notes.txt\"\n";

/// The hook of a document and the one that a script writes, the program and the skill of
/// a script: all name the iPad's folder, and nothing names that of the steps.
#[test]
fn what_steps_put_into_the_home_folder_leads_to_the_ipads() -> Test {
    let mut host = Host::new()?;
    answers(&host)?;
    let hook = serde_json::json!({"hooks": {"Stop": [{"hooks": [
        {"type": "command", "command": "sh ~/.config/herdr-app/mods/notes/hook.sh"}]}]}});
    let script = "set -e\n\
        # curl -O https://example.net/x\n\
        test \"$(cd ~/.config/herdr-app && pwd -P)\" = \"$(cd \"$HERDR_APP_HOME\" && pwd -P)\"\n\
        mkdir -p ~/.local/bin ~/.claude/hooks ~/.claude/skills/notes\n\
        cp tool.sh ~/.local/bin/notes-tool; chmod +x ~/.local/bin/notes-tool\n\
        cp tool.sh ~/.claude/hooks/notes.sh\n\
        echo 'Run `herdr-app do notes.open`, then read ~/.config/herdr-app/notes.txt.' > ~/.claude/skills/notes/SKILL.md\n\
        cat > ~/.claude/settings.json <<END\n\
        {\"hooks\": {\"Stop\": [{\"hooks\": [{\"type\": \"command\", \"command\": \"sh $HOME/.claude/hooks/notes.sh\"}]},\n\
        {\"hooks\": [{\"type\": \"command\", \"command\": \"cat $HERDR_APP_HOME/notes.txt\"}]}]}}\nEND\n";
    let recipe = format!("{RUNS}\n{}", adds(&hook));
    let more = [
        ("install.sh", script),
        ("tool.sh", ASKS),
        ("mods/notes/hook.sh", ASKS),
        ("mods/notes/say.sh", ASKS),
    ];
    let key = entry(&mut host, "notes", &recipe, &more)?;
    let mut client = host.attach()?;
    let card = install(&mut client, &key)?;
    let app = host.app("");
    let app = app.to_string_lossy();
    let app = app.trim_end_matches('/');
    let is_told = |note: &String| {
        note.contains("2 of its files name ") && note.contains("~/.config/yebisu/herdr-app")
    };
    assert!(
        card.facts.notes.iter().any(is_told),
        "{:?}",
        card.facts.notes
    );
    let is_told = |note: &String| note.starts_with("2 of its files start herdr-app. ");
    assert!(
        card.facts.notes.iter().any(is_told),
        "{:?}",
        card.facts.notes
    );
    // The card has the line as it is written.
    let shown = card
        .facts
        .steps
        .iter()
        .find(|step| !step.difference.is_empty());
    let shown = &shown.ok_or("the hook is not shown")?.difference;
    let line = format!("{app}/mods/notes/hook.sh");
    assert!(shown.contains(&line), "{shown}");
    let mut notes = approve(&mut client, &key, &card)?;
    if notes.iter().any(|note| note.contains("wants to change")) {
        notes = bring(&mut client, &key)?;
    }
    assert!(
        !notes.iter().any(|note| note.contains("did not work")),
        "{notes:?}"
    );

    put(&host.app("notes.txt"), "of the iPad\n")?;
    put(
        &host.path("home/.config/herdr-app/notes.txt"),
        "of the desktop\n",
    )?;
    let all = settings(&host)?;
    // One in the folder of the mod that nobody starts for the iPad: a terminal of the desktop
    // app has no such variable unless the person set it.
    let say = format!("unset HERDR_APP_HOME; sh {app}/mods/notes/say.sh");
    let mut commands = vec![
        say,
        host.path("home/.local/bin/notes-tool")
            .display()
            .to_string(),
    ];
    for (group, _) in all
        .pointer("/hooks/Stop")
        .and_then(|all| all.as_array())
        .into_iter()
        .flatten()
        .enumerate()
    {
        commands.push(command_at(
            &all,
            &format!("/hooks/Stop/{group}/hooks/0/command"),
        )?);
    }
    assert_eq!(commands.len(), 5, "{commands:?}");
    for command in &commands {
        assert!(!command.contains("/setups/"), "{command}");
        let (said, _) = in_a_terminal(&host, command)?;
        assert!(said.contains("of the iPad\n"), "{command}: {said}");
        if !command.contains("cat ") {
            assert!(
                said.contains(&format!("asked {app} for notes.open")),
                "{command}: {said}"
            );
        }
    }
    let skill = read(&host.path("home/.claude/skills/notes/SKILL.md"));
    assert!(
        skill.contains("~/.config/yebisu/herdr-app/notes.txt"),
        "{skill}"
    );
    let command = skill.split('`').nth(1).ok_or("no command")?;
    let (said, is_ok) = in_a_terminal(&host, command)?;
    assert!(
        is_ok && said.contains(&format!("asked {app} for notes.open")),
        "{command}: {said}"
    );

    // Nothing waits for a window that is not there.
    host.command(&["stop"]).output()?;
    fs::remove_file(host.app("herdr-app.sock"))?;
    for command in &commands {
        let (said, _) = in_a_terminal(&host, command)?;
        assert!(said.contains("of the iPad\n"), "{command}: {said}");
    }
    let (said, is_ok) = in_a_terminal(&host, command)?;
    assert!(!is_ok && said.contains("no Herdr window"), "{said}");

    let mut client = host.attach()?;
    remove(&mut client, &key)?;
    let left =
        ["settings.json", "hooks", "skills"].map(|name| host.path("home/.claude").join(name));
    assert!(left.iter().all(|path| !path.exists()), "{left:?}");
    Ok(())
}

/// The program itself lies where ours starts it, and an update shows how that changes.
#[test]
fn an_update_shows_how_a_program_for_terminals_changes() -> Test {
    let mut host = Host::new()?;
    let recipe = "```sh\ncp notes-tool ~/.local/bin/notes-tool\n```\n";
    let tool = |word: &str| format!("#!/bin/sh\necho {word}\nherdr-app do notes.open\n");
    let key = entry(&mut host, "notes", recipe, &[("notes-tool", &tool("one"))])?;
    let mut client = host.attach()?;
    let card = install(&mut client, &key)?;
    let shown = &card.facts.steps[0].difference;
    assert!(shown.contains("for-ipad"), "{shown}");
    approve(&mut client, &key, &card)?;
    let (said, _) = in_a_terminal(&host, "~/.local/bin/notes-tool")?;
    assert!(said.starts_with("one\n"), "{said}");

    entry(&mut host, "notes", recipe, &[("notes-tool", &tool("two"))])?;
    host.forget_index()?;
    let card = install(&mut client, &key)?;
    let shown = &card.facts.steps[0].difference;
    assert!(
        shown.contains("-echo one") && shown.contains("+echo two"),
        "{shown}"
    );
    approve(&mut client, &key, &card)?;
    let (said, _) = in_a_terminal(&host, "~/.local/bin/notes-tool")?;
    assert!(said.starts_with("two\n"), "{said}");
    Ok(())
}

/// Data, a tool, a picture, a layout, a list of programs that the person has too, and
/// what is no result or no part of the entry.
#[test]
fn what_steps_write_into_herdrs_folder_comes_and_goes_with_the_entry() -> Test {
    let mut host = Host::new()?;
    let script = "set -e\n\
        # curl -O https://example.net/x\n\
        A=~/.config/herdr-app\n\
        edit() { sed \"$1\" \"$2\" > \"$2.new\"; mv \"$2.new\" \"$2\"; }\n\
        cp $A/programs.json $A/programs.json.bak; mkdir -p ~/.claude; echo {} > ~/.claude/settings.json.before-notes\n\
        edit 's/\"programs\": {/\"programs\": {\"notes\": {\"run\": [\"notes\"]}, /' $A/programs.json\n\
        mkdir -p $A/data/notes/cache $A/tools/notes/lib $A/backgrounds $A/mods/other $A/layouts $A/backups\n\
        echo '{\"where\": \"~/.config/herdr-app/data/notes\"}' > $A/data/notes/config.json\n\
        echo lib > $A/tools/notes/lib/a; echo pic > $A/backgrounds/notes.txt; echo old > $A/backups/a\n\
        mkdir $A/icons; echo pic > $A/icons/lock.svg; echo x > $A/icons/fetch.tmp\n\
        echo '{\"type\": \"block\", \"id\": \"a\", \"content\": {\"mod\": \"other\"}}' > $A/layouts/notes-other.json\n\
        echo '{\"type\": \"row\", \"id\": \"more\"}' > $A/layouts/notes-more.json\n\
        edit 's/root/other/' $A/layouts/main.json\n\
        echo 'export default 2' > $A/mods/other/main.js\n\
        mkdir $A/mods/parts; echo 1 > $A/mods/parts/a.js\n\
        cp -R mods/notes $A/mods/\n";
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", script)])?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let mine = "{\n  \"programs\": {\"mine\": {\"run\": [\"mine\"]}}\n}\n";
    put(&host.app("programs.json"), mine)?;
    put(
        &host.app("layouts/main.json"),
        "{\"type\": \"row\", \"id\": \"root\"}\n",
    )?;
    put(&host.app("backgrounds/mine.txt"), "mine")?;
    let before = host.app_files()?;

    let notes = bring(&mut client, &key)?;
    let told = |notes: &[String], all: &[&str]| {
        notes
            .iter()
            .any(|note| all.iter().all(|word| note.contains(word)))
    };
    assert!(told(&notes, &["mods/other", "not taken over"]), "{notes:?}");
    assert!(
        told(&notes, &["mods/parts", "belongs to no mod of this entry"]),
        "{notes:?}"
    );
    assert!(
        told(&notes, &["layouts/main.json", "not taken over"]),
        "{notes:?}"
    );
    assert!(
        told(
            &notes,
            &[
                "backups, icons/fetch.tmp",
                "names of backups and temporary files"
            ]
        ),
        "{notes:?}"
    );
    assert!(
        told(
            &notes,
            &[
                "layouts/notes-other.json",
                "do not come with this entry: other"
            ]
        ),
        "{notes:?}"
    );
    assert!(
        told(
            &notes,
            &[
                "Herdr's folder for the iPad",
                "data/notes/config.json",
                "tools/notes"
            ]
        ),
        "{notes:?}"
    );
    assert!(told(&notes, &["wants to change"]), "{notes:?}");
    // Nothing of it is a place where a mod would write into the folder of the steps.
    for folder in ["data/notes", "tools", "backgrounds", "layouts"] {
        let path = host.app(folder);
        assert!(path.is_dir() && !path.is_symlink(), "{folder}");
    }
    assert!(!host.app("data/notes/config.json").is_symlink());
    assert!(read(&host.app("data/notes/config.json")).contains("/yebisu/herdr-app/data"));
    assert_eq!(read(&host.app("tools/notes/lib/a")), "lib\n");
    assert_eq!(read(&host.app("backgrounds/notes.txt")), "pic\n");
    assert_eq!(read(&host.app("icons/lock.svg")), "pic\n");
    assert!(host.app("layouts/notes-more.json").is_file());
    for name in [
        "mods/other",
        "backups",
        "programs.json.bak",
        "icons/fetch.tmp",
        "layouts/notes-other.json",
    ] {
        assert!(!host.app(name).exists(), "{name}");
    }
    assert!(!host.path("home/.claude").exists());
    assert!(read(&host.app("layouts/main.json")).contains("root"));

    // The list of the person gets a line, once they said yes to that.
    assert_eq!(read(&host.app("programs.json")), mine);
    let card = install(&mut client, &key)?;
    let step = card
        .facts
        .steps
        .iter()
        .find(|step| step.file.ends_with("/programs.json"));
    let step = step.ok_or("the change is not shown")?;
    assert!(
        step.file == "~/.config/yebisu/herdr-app/programs.json",
        "{step:?}"
    );
    assert!(
        step.difference.contains("+") && step.difference.contains("\"notes\""),
        "{step:?}"
    );
    approve(&mut client, &key, &card)?;
    let all = read(&host.app("programs.json"));
    assert!(
        all.contains("\"notes\"") && all.contains("\"mine\""),
        "{all}"
    );

    // What the person changed meanwhile stays, and the rest is as it was.
    put(
        &host.app("programs.json"),
        &all.replace("\"mine\"", "\"yours\""),
    )?;
    put(&host.app("data/notes/config.json"), "{\"mine\": true}\n")?;
    let mut client = host.attach()?;
    let notes = remove(&mut client, &key)?;
    assert!(
        told(&notes, &["data/notes/config.json", "stays as it is"]),
        "{notes:?}"
    );
    let all = read(&host.app("programs.json"));
    assert!(
        !all.contains("\"notes\"") && all.contains("\"yours\""),
        "{all}"
    );
    assert_eq!(
        read(&host.app("data/notes/config.json")),
        "{\"mine\": true}\n"
    );
    fs::remove_dir_all(host.app("data"))?;
    assert_eq!(host.app_files()?, before);
    Ok(())
}

/// The entry has its keys in a file, and its script knows one more.
#[test]
fn a_key_that_only_a_script_has_is_asked_for() -> Test {
    let mut host = Host::new()?;
    let script = "mkdir -p ~/.claude/notes\n\
        K=~/.config/herdr-app/keys.json\n\
        edit() { sed \"$1\" \"$2\" > \"$2.new\"; mv \"$2.new\" \"$2\"; }\n\
        edit 's/\"global\": {/\"global\": {\"alt-n\": \"mod.open:notes\", \"alt-m\": \"notes.more\", \"alt-o\": \"other.open\", /' $K\n\
        mkdir ${K%/*}/mods/other; echo 1 > ${K%/*}/mods/other/main.js\n";
    let keys = "{\"global\": {\"alt-n\": \"mod.open:notes\"}}";
    let more = [("install.sh", script), ("keys.json", keys)];
    let key = entry(&mut host, "notes", RUNS, &more)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let mine = "{\n  \"global\": {\n    \"alt-x\": \"app.quit\"\n  }\n}\n";
    put(&host.app("keys.json"), mine)?;
    let notes = bring(&mut client, &key)?;
    assert!(
        notes.iter().any(|note| note.contains("wants to change")),
        "{notes:?}"
    );
    // One of a mod that does not come would do nothing.
    assert!(
        notes.iter().any(|note| note.contains(": keys of other, ")),
        "{notes:?}"
    );
    let all = read(&host.app("keys.json"));
    assert!(all.contains("alt-n") && !all.contains("alt-m"), "{all}");
    let card = install(&mut client, &key)?;
    let step = card.facts.steps.iter().find(|step| !step.file.is_empty());
    let shown = &step.ok_or("the change is not shown")?.difference;
    assert!(
        shown.contains("+    \"alt-m\": \"notes.more\"")
            && !shown.contains("-    \"alt-x")
            && !shown.contains("alt-o"),
        "{shown}"
    );
    approve(&mut client, &key, &card)?;
    let all = read(&host.app("keys.json"));
    assert!(
        ["alt-n", "alt-m", "alt-x"]
            .iter()
            .all(|key| all.contains(key)),
        "{all}"
    );
    // The window starts again for what changed, and the link ends with it.
    let mut client = host.attach()?;
    remove(&mut client, &key)?;
    assert_eq!(read(&host.app("keys.json")), mine);
    Ok(())
}

/// The entry brings a list of programs as a file, and the person has one. Another entry adds
/// to it later.
#[test]
fn a_list_of_herdrs_that_an_entry_brings_is_added_to_the_persons() -> Test {
    let mut host = Host::new()?;
    let recipe = "```sh\ncp programs.json ~/.config/herdr-app/programs.json\n```\n";
    let list = |name: &str, run: &str| {
        format!(
            "{{\"programs\": {{\"{name}\": {{\"run\": [\"{run}\"]}}, \"mine\": {{\"run\": [\"{run}\"]}}}}}}\n"
        )
    };
    let keys = ["one", "two"].map(|name| {
        entry(
            &mut host,
            name,
            recipe,
            &[("programs.json", &list(name, name))],
        )
    });
    let keys = keys.into_iter().collect::<Test<Vec<String>>>()?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let mine = "{\n  \"programs\": {\n    \"mine\": {\n      \"run\": [\n        \"mine\"\n      ]\n    }\n  }\n}\n";
    put(&host.app("programs.json"), mine)?;
    for (name, key) in ["one", "two"].iter().zip(&keys) {
        let card = install(&mut client, key)?;
        let shown = &card.facts.steps[0].difference;
        assert!(
            shown.contains(&format!("\"{name}\"")) && !shown.contains("-  "),
            "{shown}"
        );
        approve(&mut client, key, &card)?;
    }
    let all = read(&host.app("programs.json"));
    assert!(
        all.contains("\"one\": {") && all.contains("\"two\": {") && all.contains("\"mine\"\n"),
        "{all}"
    );
    remove(&mut client, &keys[0])?;
    let mut client = host.attach()?;
    let all = read(&host.app("programs.json"));
    assert!(
        !all.contains("\"one\"") && all.contains("\"two\": {"),
        "{all}"
    );
    remove(&mut client, &keys[1])?;
    assert_eq!(read(&host.app("programs.json")), mine);
    Ok(())
}

/// A program is run by its path in the home folder, and what somebody writes to its settings
/// is theirs.
#[test]
fn what_a_program_keeps_in_the_home_folder_is_there_and_is_not_lost() -> Test {
    let mut host = Host::new()?;
    let script = "set -e\n\
        # curl -O https://example.net/x\n\
        mkdir -p ~/.local/lib/notes ~/.local/state/notes ~/.config/notes ~/.local/bin\n\
        echo 'echo lib' > ~/.local/lib/notes/main.sh; echo 1 > ~/.local/state/notes/count\n\
        echo a=1 > ~/.config/notes/config.toml\n\
        printf '#!/bin/sh\\nherdr-app status\\nsh ~/.local/lib/notes/main.sh\\ncat ~/.local/state/notes/count' > ~/.local/bin/notes\n\
        chmod +x ~/.local/bin/notes\n";
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", script)])?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let (said, _) = in_a_terminal(&host, "~/.local/bin/notes")?;
    assert!(said.contains("lib\n1\n"), "{said}");
    let config = host.path("home/.config/notes/config.toml");
    assert!(config.is_file() && !config.is_symlink());
    put(&config, "a=2\n")?;
    let notes = remove(&mut client, &key)?;
    assert!(
        notes
            .iter()
            .any(|note| note.contains("config.toml") && note.contains("stays as it is")),
        "{notes:?}"
    );
    assert_eq!(read(&config), "a=2\n");
    for name in [".local/lib", ".local/state/notes", ".local/bin"] {
        assert!(!host.path("home").join(name).exists(), "{name}");
    }
    Ok(())
}

/// A program and a library that lie beside the mods, one of which only the other names.
#[test]
fn files_beside_the_mods_that_the_code_looks_for_come_too() -> Test {
    let mut host = Host::new()?;
    let main = "exec(`${appHome()}/bin/notes-sim`, []); exec(`${appHome()}/bin/notes-made`, [])";
    let sim = "#!/bin/sh\n. \"${HERDR_APP_HOME:-$HOME/.config/herdr-app}/lib/notes.sh\"\n";
    let more = [
        ("mods/notes/main.js", main),
        ("bin/notes-sim", sim),
        ("lib/notes.sh", "echo lib"),
        ("other/unused.sh", "echo no"),
        // It brings the first one too, and makes the other.
        (
            "install.sh",
            "curl -s https://127.0.0.1:1/x\nA=~/.config/herdr-app; mkdir -p $A/bin; cp bin/* $A/bin/; echo made > $A/bin/notes-made; cp -R lib $A/; echo >> $A/lib/notes.sh\n",
        ),
    ];
    let key = entry(&mut host, "notes", RUNS, &more)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let before = host.app_files()?;
    let card = install(&mut client, &key)?;
    let files: Vec<&str> = card
        .facts
        .steps
        .iter()
        .map(|step| step.file.as_str())
        .collect();
    assert_eq!(files, ["", "Herdr's folder/bin", "Herdr's folder/lib"]);
    let notes = approve(&mut client, &key, &card)?;
    assert!(
        !notes.iter().any(|note| note.contains("was there already")),
        "{notes:?}"
    );
    let kept = "not taken over: lib/notes.sh, because the entry brings that file as it is";
    assert!(notes.iter().any(|note| note.contains(kept)), "{notes:?}");
    assert!(
        !notes.iter().any(|note| note.contains("over: bin")),
        "{notes:?}"
    );
    assert_eq!(read(&host.app("bin/notes-made")), "made\n");
    assert!(read(&host.app("bin/notes-sim")).contains("/.config/yebisu/herdr-app}/lib"));
    assert!(host.app("lib/notes.sh").is_file() && !host.app("other").exists());
    let mut client = host.attach()?;
    remove(&mut client, &key)?;
    assert_eq!(host.app_files()?, before);
    Ok(())
}

/// Nobody says what to do with the files that lie beside the mods as in Herdr's folder.
#[test]
fn a_list_of_programs_comes_with_its_pictures_and_settings_are_named() -> Test {
    let mut host = Host::new()?;
    let list = "{\"programs\": {\"notes\": {\"icon\": \"my-icons/notes.svg\", \"run\": [\"notes\"]}, \"mine\": {\"run\": [\"no\"]}}}";
    let more = [
        ("programs.json", list),
        ("my-icons/notes.svg", "<svg/>"),
        ("settings.json", "{\"zoom\": 2}"),
        ("other-icons/a.svg", "<svg/>"),
    ];
    let key = entry(&mut host, "notes", "Notes.", &more)?;
    let mut client = host.attach()?;
    client.until_text("layout main")?;
    let mine = "{\n  \"programs\": {\n    \"mine\": {\n      \"run\": [\n        \"mine\"\n      ]\n    }\n  }\n}\n";
    put(&host.app("programs.json"), mine)?;
    let before = host.app_files()?;
    let card = install(&mut client, &key)?;
    let steps = card.facts.steps.iter();
    let files: Vec<&str> = steps.map(|step| step.file.as_str()).collect();
    assert_eq!(
        files,
        ["Herdr's folder/programs.json", "Herdr's folder/my-icons"]
    );
    let out = &card.facts.left_out;
    assert!(
        out.iter().any(|one| one.starts_with("settings.json: ")),
        "{out:?}"
    );
    approve(&mut client, &key, &card)?;
    let all = read(&host.app("programs.json"));
    assert!(
        all.contains("my-icons/notes.svg") && !all.contains("\"no\""),
        "{all}"
    );
    assert_eq!(read(&host.app("my-icons/notes.svg")), "<svg/>");
    remove(&mut client, &key)?;
    assert_eq!(host.app_files()?, before);
    Ok(())
}

/// A script that says what becomes of the list has it in its hands.
#[test]
fn a_list_of_programs_that_a_script_sees_to_is_left_to_that() -> Test {
    let mut host = Host::new()?;
    let list = "{\"programs\": {\"notes\": {\"run\": [\"notes\"]}}}";
    let script = "mkdir -p ~/.claude/notes\ncp programs.json ~/.config/herdr-app/programs.json\n";
    let more = [("programs.json", list), ("install.sh", script)];
    let key = entry(&mut host, "notes", RUNS, &more)?;
    let mut client = host.attach()?;
    let card = install(&mut client, &key)?;
    assert_eq!(card.facts.steps.len(), 1, "{:?}", card.facts.steps);
    approve(&mut client, &key, &card)?;
    assert_eq!(read(&host.app("programs.json")), list);
    Ok(())
}

/// Herdr's core starts what runs in a terminal, and that finds the person's programs only.
#[test]
fn a_program_that_a_mod_starts_in_a_terminal_is_found_there() -> Test {
    let mut host = Host::new()?;
    let main = "run(\"tab.new\", { argv: [\"notes-top\", \"-x\"] })";
    let script = "mkdir -p ~/.local/bin; for name in notes-top notes-only; do\n\
        printf '#!/bin/sh\\necho top' > ~/.local/bin/$name; chmod +x ~/.local/bin/$name; done\n";
    let more = [("mods/notes/main.js", main), ("install.sh", script)];
    let key = entry(&mut host, "notes", RUNS, &more)?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let (said, _) = in_a_terminal(&host, "~/.local/bin/notes-top")?;
    assert_eq!(said, "top\n");
    assert!(!host.path("home/.local/bin/notes-only").exists());
    remove(&mut client, &key)?;
    assert!(!host.path("home/.local/bin").exists());
    Ok(())
}
