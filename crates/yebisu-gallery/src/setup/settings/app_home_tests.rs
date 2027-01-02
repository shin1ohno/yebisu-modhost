use super::*;

fn stays(text: &str) {
    assert_eq!(led(text), None, "{text}");
}

fn leads(text: &str, to: &str) {
    assert_eq!(led(text).as_deref(), Some(to), "{text}");
    // Once is enough.
    let again = led(to);
    assert!(
        again.is_none_or(|again| again == to) || to.contains(USUAL),
        "{to}"
    );
}

#[test]
fn all_patterns_can_be_read() {
    assert_eq!(broken_patterns(), Vec::<&str>::new());
}

/// As they stand in scripts, settings, mods and what an agent reads.
#[test]
fn a_path_leads_to_the_ipads_folder_however_it_is_written() {
    for (text, to) in [
        (
            "sh ~/.config/herdr-app/mods/a/b.sh",
            "sh ~/.config/yebisu/herdr-app/mods/a/b.sh",
        ),
        (
            "\"$HOME/.config/herdr-app\"",
            "\"$HOME/.config/yebisu/herdr-app\"",
        ),
        (
            "\"$HOME\"/.config/herdr-app/x",
            "\"$HOME\"/.config/yebisu/herdr-app/x",
        ),
        (
            "`${home()}/.config/herdr-app/a`",
            "`${home()}/.config/yebisu/herdr-app/a`",
        ),
        (
            "${HERDR_APP_HOME:-${XDG_CONFIG_HOME:-$HOME/.config}/herdr-app}",
            "${HERDR_APP_HOME:-${XDG_CONFIG_HOME:-$HOME/.config}/yebisu/herdr-app}",
        ),
        (
            "join(home, \".config\", \"herdr-app\", \"x\")",
            "join(home, \".config\", \"yebisu/herdr-app\", \"x\")",
        ),
        (
            "Path.home() / '.config' / 'herdr-app'",
            "Path.home() / '.config' / 'yebisu/herdr-app'",
        ),
        (
            "Path.home() / \".config/herdr-app\"",
            "Path.home() / \".config/yebisu/herdr-app\"",
        ),
        (
            "join(env.XDG_CONFIG_HOME || join(home, \".config\"), \"herdr-app\")",
            "join(env.XDG_CONFIG_HOME || join(home, \".config\"), \"yebisu/herdr-app\")",
        ),
        (
            "join(process.env.XDG_CONFIG_HOME, \"herdr-app\")",
            "join(process.env.XDG_CONFIG_HOME, \"yebisu/herdr-app\")",
        ),
        (
            "return config_home().join(\"herdr-app\")",
            "return config_home().join(\"yebisu/herdr-app\")",
        ),
        ("(config / 'herdr-app')", "(config / 'yebisu/herdr-app')"),
        (
            "DIR=\"$CONFIG_HOME/herdr-app/themes\"",
            "DIR=\"$CONFIG_HOME/yebisu/herdr-app/themes\"",
        ),
        (
            "home + \"/.config\" + \"/herdr-app\"",
            "home + \"/.config\" + \"/yebisu/herdr-app\"",
        ),
        (
            "ExecStart=%h/.config/herdr-app/x",
            "ExecStart=%h/.config/yebisu/herdr-app/x",
        ),
        (
            "(Path.home() / \".config\" / (\"herdr-app\" if a else b))",
            "(Path.home() / \".config\" / (\"yebisu/herdr-app\" if a else b))",
        ),
        (
            "Saved in ~/.config/herdr-app.",
            "Saved in ~/.config/yebisu/herdr-app.",
        ),
        (
            "读 ~/.config/herdr-app里",
            "读 ~/.config/yebisu/herdr-app里",
        ),
        // A home folder is found by taking off the rest.
        (
            "appHome().replace(/\\/\\.config\\/herdr-app\\/?$/, \"\")",
            "appHome().replace(/\\/\\.config\\/yebisu\\/herdr-app\\/?$/, \"\")",
        ),
        (
            "/^(.*)[\\\\/]\\.config[\\\\/]herdr-app[\\\\/]?$/",
            "/^(.*)[\\\\/]\\.config[\\\\/]yebisu[\\\\/]herdr-app[\\\\/]?$/",
        ),
        (
            "dir.lastIndexOf(\"/.config/herdr-app\")",
            "dir.lastIndexOf(\"/.config/yebisu/herdr-app\")",
        ),
    ] {
        leads(text, to);
    }
}

#[test]
fn what_is_no_path_to_that_folder_stays() {
    for text in [
        // The program, and others of its name.
        "herdr-app do notes.open",
        "exec(\"herdr-app\", [\"do\"])",
        "$HOME/.local/bin/herdr-app",
        "config herdr-app do x",
        "https://github.com/me/herdr-app/blob/main/config/herdr-app/x",
        // Folders beside it.
        "~/.config/herdr-app-work/mods",
        "~/.config/herdr-app.before",
        "ls ~/.config/herdr-app*",
        "`${home}/.config/herdr-app${suffix}`",
        "~/.config/herdr/config.toml",
        // Settings of something else.
        "{ ...this.config, \"herdr-app\": true }",
        "[this.config, \"herdr-app\"]",
        "~/.config/yebisu/herdr-app/mods",
    ] {
        stays(text);
    }
}

/// There is no iPad's folder there.
#[test]
fn what_is_said_about_another_computer_stays() {
    for text in [
        "run([\"hc\", \"exec\", \"--on\", m, \"--\", \"test\", \"-d\", \".config/herdr-app/mods\"])",
        "return { on: parts[0], path: `.config/herdr-app/${DIR}/a.json` };",
        "const root = machine ? `${await homeOn(machine)}/.config/herdr-app` : appHome();",
        "ssh \"$host\" 'ls ~/.config/herdr-app'",
        "const REMOTE_DIR = \"~/.config/herdr-app/x\";",
        "/mnt/c/Users/me/.config/herdr-app",
    ] {
        stays(text);
    }
    // Only on its own line.
    leads(
        "ssh host ls\nls ~/.config/herdr-app\n",
        "ssh host ls\nls ~/.config/yebisu/herdr-app\n",
    );
}

/// A tool that guards the person's folders has to guard both, and one that looks for a
/// file finds it in either.
#[test]
fn a_list_of_places_has_both() {
    leads(
        "GUARDED = (\".config/herdr-app\", \".config/gh\", \".ssh\")",
        "GUARDED = (\".config/yebisu/herdr-app\", \".config/herdr-app\", \".config/gh\", \".ssh\")",
    );
    leads(
        "const AT = [\n  '~/.claude/x.py',\n  '~/.config/herdr-app/mods/a/x.py',\n];",
        "const AT = [\n  '~/.claude/x.py',\n  '~/.config/yebisu/herdr-app/mods/a/x.py', '~/.config/herdr-app/mods/a/x.py',\n];",
    );
    // It is meant for every computer.
    leads(
        "REMOTE = [\".local/share/x\", \".config/herdr-app/mods/a/x\"]",
        "REMOTE = [\".local/share/x\", \".config/yebisu/herdr-app/mods/a/x\", \".config/herdr-app/mods/a/x\"]",
    );
    // The parts of one path.
    leads(
        "join(home, \".config/herdr-app\", \".state\")",
        "join(home, \".config/yebisu/herdr-app\", \".state\")",
    );
}

#[test]
fn documents_are_told_from_what_an_agent_goes_by() {
    for name in [
        "README.md",
        "README.ja.md",
        "readme_zh.md",
        "LICENSE",
        "docs/a.md",
        "RECIPE.md",
        "CHANGELOG",
    ] {
        assert!(is_document(Path::new(name)), "{name}");
    }
    for name in [
        "SKILL.md",
        "main.js",
        "AGENTS.md",
        "UPDATE.md",
        "prompts/a.md",
        "history.py",
        "securityd",
    ] {
        assert!(!is_document(Path::new(name)), "{name}");
    }
}

/// From a terminal the program on the `PATH` is that of the desktop app, or there is none.
#[test]
fn herdrs_program_gets_another_one_in_its_place_where_it_is_started() {
    for (text, to) in [
        ("herdr-app do notes.open", "/p/herdr-app do notes.open"),
        ("Run `herdr-app status`.", "Run `/p/herdr-app status`."),
        ("out=$(herdr-app do a)", "out=$(/p/herdr-app do a)"),
        (
            "command -v herdr-app >/dev/null || exit",
            "command -v /p/herdr-app >/dev/null || exit",
        ),
        (
            "run([\"herdr-app\", \"do\", name])",
            "run([\"/p/herdr-app\", \"do\", name])",
        ),
        (
            "execFileSync('herdr-app', args)",
            "execFileSync('/p/herdr-app', args)",
        ),
        (
            "shutil.which(\"herdr-app\")",
            "shutil.which(\"/p/herdr-app\")",
        ),
        (
            "\"$HOME/.local/bin/herdr-app\" do a",
            "\"/p/herdr-app\" do a",
        ),
    ] {
        assert_eq!(called(text, "/p/herdr-app").as_deref(), Some(to), "{text}");
    }
    for text in [
        "pgrep -x herdr-app",
        "if name in (\"herdr-app\", \"hc\"):",
        "the herdr-app window",
        "~/.config/herdr-app/mods",
        "herdr-app-kiosk do x",
        "/opt/herdr-app do x",
        "title: \"herdr-app\"",
    ] {
        assert_eq!(called(text, "/p/herdr-app"), None, "{text}");
    }
}
