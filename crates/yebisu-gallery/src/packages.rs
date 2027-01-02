//! The command that installs a program on this host, and programs that the code of an
//! entry starts and that are not here.

use std::collections::BTreeMap;

use crate::{
    place::text::{patterns, tail},
    tools::{Programs, Tool},
};

patterns! {
    STARTS = r#"(?<![.\w])(?:exec|spawn)\(\s*["'`]([A-Za-z][\w.+-]+)["'`]\s*,\s*\["#;
    COMMENT = r"(?m)^\s*(//|\*).*$";
    /// Words before a call that say it is for one kind of computer.
    FOR_ONE = r"(?i)platform|windows|win32|macos|darwin|isMac|isWin|linux";
    SYSTEM = r"^(?:sudo )?(brew|apt|apt-get|dnf|pacman)\b";
}

/// Programs of one system, which others do without.
const ELSEWHERE: &str = "osascript open pbcopy pbpaste launchctl defaults sips afplay say mdfind mdls security screencapture pmset ioreg sw_vers swiftc swift xcrun xcodebuild plutil caffeinate vm_stat powermetrics networksetup scutil brew ditto codesign textutil lsappinfo qlmanage system_profiler terminal-notifier shortcuts powershell powershell.exe cmd cmd.exe wsl wsl.exe explorer explorer.exe where clip clip.exe rundll32 rundll32.exe tasklist taskkill cygpath wslpath hyprctl swaymsg niri kitty py taskmgr powercfg memory_pressure blueutil ghostty wezterm alacritty gnome-terminal konsole wt gtimeout gdate greadlink ggrep gsed pngpaste xdg-open wl-copy wl-paste xclip xsel systemctl journalctl hc herdr herdr-app claude codex gemini opencode pi omp agy";

/// So many missing programs are enough to know that something is missing.
const MOST: usize = 8;

/// A package manager: its program, how it installs, and the place of its names in
/// [`NAMES`].
const MANAGERS: [(&str, &str, usize); 4] = [
    ("brew", "brew install", 0),
    ("apt-get", "sudo apt install", 1),
    ("dnf", "sudo dnf install", 2),
    ("pacman", "sudo pacman -S", 3),
];

/// Packages for Homebrew, Debian, Fedora and Arch. A dash is none; one name alone is
/// the same for all.
const NAMES: [(&str, [&str; 4]); 48] = [
    // keep-sorted start
    ("awk", ["gawk", "gawk", "gawk", "gawk"]),
    ("bat", ["bat", "bat", "bat", "bat"]),
    ("bluetoothctl", ["-", "bluez", "bluez", "bluez-utils"]),
    ("btop", ["btop", "btop", "btop", "btop"]),
    ("bun", ["oven-sh/bun/bun", "-", "-", "bun"]),
    ("cargo", ["rust", "cargo", "cargo", "rust"]),
    ("chafa", ["chafa", "chafa", "chafa", "chafa"]),
    (
        "convert",
        ["imagemagick", "imagemagick", "ImageMagick", "imagemagick"],
    ),
    ("curl", ["curl", "curl", "curl", "curl"]),
    (
        "delta",
        ["git-delta", "git-delta", "git-delta", "git-delta"],
    ),
    ("deno", ["deno", "-", "-", "deno"]),
    ("docker", ["docker", "docker.io", "docker-cli", "docker"]),
    ("eza", ["eza", "eza", "eza", "eza"]),
    ("fd", ["fd", "fd-find", "fd-find", "fd"]),
    ("ffmpeg", ["ffmpeg", "ffmpeg", "ffmpeg-free", "ffmpeg"]),
    ("fzf", ["fzf", "fzf", "fzf", "fzf"]),
    ("gh", ["gh", "gh", "gh", "github-cli"]),
    ("git", ["git", "git", "git", "git"]),
    ("glab", ["glab", "glab", "glab", "glab"]),
    ("glow", ["glow", "-", "glow", "glow"]),
    ("go", ["go", "golang", "golang", "go"]),
    ("htop", ["htop", "htop", "htop", "htop"]),
    ("jq", ["jq", "jq", "jq", "jq"]),
    ("lazygit", ["lazygit", "lazygit", "-", "lazygit"]),
    (
        "magick",
        ["imagemagick", "imagemagick", "ImageMagick", "imagemagick"],
    ),
    ("mpv", ["mpv", "mpv", "mpv", "mpv"]),
    ("node", ["node", "nodejs", "nodejs", "nodejs"]),
    ("npm", ["node", "npm", "nodejs-npm", "npm"]),
    ("npx", ["node", "npm", "nodejs-npm", "npm"]),
    ("nvim", ["neovim", "neovim", "neovim", "neovim"]),
    (
        "pip3",
        ["python", "python3-pip", "python3-pip", "python-pip"],
    ),
    ("playerctl", ["-", "playerctl", "playerctl", "playerctl"]),
    ("pnpm", ["pnpm", "-", "pnpm", "pnpm"]),
    (
        "psql",
        [
            "libpq",
            "postgresql-client",
            "postgresql",
            "postgresql-libs",
        ],
    ),
    ("python3", ["python", "python3", "python3", "python"]),
    ("redis-cli", ["redis", "redis-tools", "redis", "redis"]),
    ("rg", ["ripgrep", "ripgrep", "ripgrep", "ripgrep"]),
    ("sox", ["sox", "sox", "sox", "sox"]),
    ("sqlite3", ["sqlite", "sqlite3", "sqlite", "sqlite"]),
    ("starship", ["starship", "starship", "-", "starship"]),
    ("tmux", ["tmux", "tmux", "tmux", "tmux"]),
    ("tree", ["tree", "tree", "tree", "tree"]),
    ("uv", ["uv", "-", "uv", "uv"]),
    ("vim", ["vim", "vim", "vim-enhanced", "vim"]),
    ("wget", ["wget", "wget", "wget", "wget"]),
    ("yazi", ["yazi", "-", "-", "yazi"]),
    ("yq", ["yq", "yq", "yq", "go-yq"]),
    ("zoxide", ["zoxide", "zoxide", "zoxide", "zoxide"]),
    // keep-sorted end
];

/// The exact command for this host, if it is known.
fn command(name: &str, here: &Programs) -> Option<String> {
    let (_, install, column) = MANAGERS.iter().find(|(program, ..)| here.has(program))?;
    let (_, names) = NAMES.iter().find(|(program, _)| *program == name)?;
    let package = names.get(*column).filter(|package| **package != "-")?;
    Some(format!("{install} {package}"))
}

/// Whether a command is for a package manager that this host does not have.
fn is_foreign(command: &str, here: &Programs) -> bool {
    SYSTEM.groups(command).is_some_and(|groups| {
        let manager = groups.text(1);
        !here.has(manager)
    })
}

/// Programs the code starts by name, on every system, that are not here; the most
/// used first.
fn absent(code: &str, here: &Programs) -> Vec<String> {
    let code = COMMENT.replace(code, |_| String::new());
    let mut counts: BTreeMap<String, usize> = BTreeMap::new();
    for call in STARTS.all(&code) {
        let name = call.text(1);
        let before = tail(&code[..call.all().start], 260);
        let is_known = ELSEWHERE.split(' ').any(|other| other == name) || name.ends_with(".exe");
        if !is_known && !here.has(name) && !FOR_ONE.is_in(before) {
            *counts.entry(name.to_owned()).or_default() += 1;
        }
    }
    let mut all: Vec<(String, usize)> = counts.into_iter().collect();
    all.sort_by(|one, other| other.1.cmp(&one.1).then_with(|| one.0.cmp(&other.0)));
    all.into_iter().take(MOST).map(|(name, _)| name).collect()
}

/// The programs of an entry for this host: with the command that works here where one
/// is known, with those that only its code names, and without those that one of its
/// steps installs.
pub fn for_host(
    tools: Vec<Tool>,
    code: &str,
    is_provided: &dyn Fn(&str) -> bool,
    here: &Programs,
) -> Vec<Tool> {
    let mut out: Vec<Tool> = Vec::new();
    for mut tool in tools {
        if tool.is_missing && is_provided(&tool.name) {
            continue;
        }
        if is_foreign(&tool.command, here) || SYSTEM.is_in(&tool.command) {
            tool.command = command(&tool.name, here).unwrap_or(tool.command);
        }
        out.push(tool);
    }
    for name in absent(code, here) {
        if !is_provided(&name) && !out.iter().any(|tool| tool.name == name) {
            out.push(Tool {
                command: command(&name, here).unwrap_or_default(),
                name,
                is_missing: true,
            });
        }
    }
    out
}

#[cfg(test)]
#[path = "packages_tests.rs"]
mod tests;
