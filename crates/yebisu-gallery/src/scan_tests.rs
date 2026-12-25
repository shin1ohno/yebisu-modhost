use super::{Findings, scan};

fn words(all: &std::collections::BTreeSet<String>) -> Vec<&str> {
    all.iter().map(String::as_str).collect()
}

#[test]
fn programs_are_found_where_the_code_starts_them() {
    let found = scan(
        r#"const { stdout } = await exec("git", ["status"]);
        exec('/usr/bin/open', [url]); exec(`ps aux`); run({ command: ["tmux", "ls"] });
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
    assert_eq!(scan(script), Findings::default());
}
