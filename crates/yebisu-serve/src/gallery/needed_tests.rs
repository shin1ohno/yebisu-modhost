use super::*;

#[test]
fn paths_in_herdrs_folder_are_found_in_code() {
    for (text, path) in [
        (
            "exec python3 \"$HOME/.config/herdr-app/bin/sim\"",
            "bin/sim",
        ),
        ("exec(`${appHome()}/helpers/a.py`)", "helpers/a.py"),
        ("join(appHome(), \"lib\", \"a.mjs\")", "lib/a.mjs"),
        (
            "sh \"${HERDR_APP_HOME:-$HOME/.config/herdr-app}/tools/a.sh\"",
            "tools/a.sh",
        ),
        ("appHome() + '/bin/a'", "bin/a"),
        ("join(config, 'herdr-app', 'bin', 'a')", "bin/a"),
        (
            "sh \"${XDG_CONFIG_HOME:-$HOME/.config}/herdr-app/bin/a\"",
            "bin/a",
        ),
        (
            "const APP = process.env.HERDR_APP_HOME || x;\nrun(`${APP}/bin/a`)",
            "bin/a",
        ),
        (
            "HOME = os.path.expanduser(\"~/.config/herdr-app\")\nos.path.join(HOME, \"bin\", \"a\")",
            "bin/a",
        ),
        (
            "APP=\"${HERDR_APP_HOME:-$HOME/.config/herdr-app}\"\nexec \"$APP/bin/a\" x",
            "bin/a",
        ),
        (
            "const dir = () => appHome();\nread(`${dir()}/lib/a.json`)",
            "lib/a.json",
        ),
    ] {
        assert!(
            paths_in(text).contains(path),
            "{text}: {:?}",
            paths_in(text)
        );
    }
    for text in [
        "  // Copied from ~/.config/herdr-app/bin/a",
        "exec('herdr-app', ['do', 'x'])",
        "const home = os.homedir(); read(`${home}/bin/a`)",
        "https://example.net/bin/a",
        // A folder of the repository.
        "sh herdr-app/bin/a",
    ] {
        assert!(
            !paths_in(text).iter().any(|path| path.contains("bin")),
            "{text}: {:?}",
            paths_in(text)
        );
    }
}
