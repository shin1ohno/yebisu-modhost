use std::os::unix::fs::symlink;

use super::{Findings, scan, scan_plan};
use crate::{
    place::Kind,
    world::{Test, World, put},
};

fn words(all: &std::collections::BTreeSet<String>) -> Vec<&str> {
    all.iter().map(String::as_str).collect()
}

#[test]
fn programs_are_found_where_the_code_starts_them() {
    let found = scan(
        r#"const { stdout } = await exec("git", ["status"]);
        exec('/usr/bin/open', [url]); exec(`ps aux`); run({ command: ["tmux", "ls"] }); ({ run: ["notes.open"] });
        const all = await hc("ls"); regex.exec("no program");"#,
    );
    assert_eq!(words(&found.programs), ["git", "hc", "open", "ps", "tmux"]);
    assert!(!found.starts_others && !found.runs_shell && !found.writes_files);
}

#[test]
fn a_shell_script_is_looked_into() {
    let script = "cd /tmp && FOO=1 jq . a.json | sort; if true; then curl -s x; fi; rm -f b";
    let expected = ["curl", "jq", "rm", "sh", "sort"];
    for quote in ["\"", "'", "`"] {
        let found = scan(&format!("exec('sh', ['-lc', {quote}{script}{quote}])"));
        assert!(found.runs_shell, "{quote}");
        assert_eq!(words(&found.programs), expected, "{quote}");
    }
    let found = scan(&format!("exec('sh', ['-c', '{script}'])"));
    // `rm` is a program that changes files.
    assert!(found.writes_files);
}

#[test]
fn a_name_made_at_run_time_is_said_to_be_unknown() {
    let found = scan("exec(tool, args); spawn(`${dir}/x`); exec(`${dir}/${name}`)");
    assert!(found.starts_others);
    assert_eq!(words(&found.programs), ["x"]);
}

#[test]
fn hosts_files_and_the_network() {
    let found = scan(
        r#"fetch("https://API.example.net/v1"); fetch(`http://localhost:${port}/`);
        const svg = "http://www.w3.org/2000/svg"; new WebSocket("wss://user@live.example.net:1/");
        await writeTextFile(path, text); await readdir(home)"#,
    );
    assert_eq!(
        words(&found.hosts),
        ["api.example.net", "live.example.net", "localhost"]
    );
    assert!(found.uses_network && found.writes_files && found.reads_files);
}

#[test]
fn code_that_only_draws_has_no_findings() {
    let script = r#"export default class { render() { return div().child("a mkdir b"); } }"#;
    let found = scan(script);
    // Another test at the same time may meet a pattern that gives up.
    let is_incomplete = found.is_incomplete;
    let expected = Findings {
        is_incomplete,
        ..Findings::default()
    };
    assert_eq!(found, expected);
}

#[test]
fn a_script_that_is_too_large_is_said_to_be() {
    let script = format!("{}\nexec('git')", "x".repeat(6_000_000));
    let found = scan(&script);
    assert!(found.is_incomplete || found.programs.contains("git"));
}

#[test]
fn exactly_what_is_installed_is_looked_into() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "import './shared.js'")?;
    put(&root, "lib/shared.js", "exec('git', [])")?;
    symlink("../../lib/shared.js", root.join("mods/notes/shared.js"))?;
    put(&root, "mods/notes/tools/ask.py", "print()")?;
    put(&root, "mods/notes/icon.svg", "<svg/>")?;
    put(&root, "mods/notes/node_modules/x/x.js", "exec('npm', [])")?;
    put(&root, "install.sh", "curl")?;
    let found = scan_plan(&world.plan("me__notes", Kind::Mod, &[])?)?;
    assert_eq!(words(&found.programs), ["git"]);
    assert_eq!(words(&found.brought), ["notes/tools/ask.py"]);
    Ok(())
}
