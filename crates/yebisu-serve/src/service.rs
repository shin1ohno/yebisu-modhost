//! The files that make the resident program a service of the person: a systemd
//! user unit on Linux, a launchd agent on macOS. They are printed or written;
//! only `--enable` hands them to the system.

use std::{env, fs, path::PathBuf, process::Command};

use crate::{Error, Result, places::Places};

pub const UNIT: &str = "yebisu-modhost.service";
pub const LABEL: &str = "com.shin1ohno.yebisu-modhost";

const UNIT_FILE: &str = include_str!("../service/yebisu-modhost.service");
const AGENT_FILE: &str = include_str!("../service/com.shin1ohno.yebisu-modhost.plist");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum System {
    Systemd,
    Launchd,
}

impl System {
    pub const HERE: Self = if cfg!(target_os = "macos") {
        Self::Launchd
    } else {
        Self::Systemd
    };

    /// Where the system looks for the file.
    pub fn file(self, places: &Places) -> PathBuf {
        match self {
            Self::Systemd => {
                let config = env::var_os("XDG_CONFIG_HOME").filter(|value| !value.is_empty());
                let config = config.map_or_else(|| places.home.join(".config"), PathBuf::from);
                config.join("systemd/user").join(UNIT)
            }
            Self::Launchd => {
                let agents = places.home.join("Library/LaunchAgents");
                agents.join(format!("{LABEL}.plist"))
            }
        }
    }

    /// The file for this installation.
    pub fn text(self, program: &str, log: &str) -> Result<String> {
        if [program, log]
            .iter()
            .any(|path| path.contains(['\n', '\r']))
        {
            return Err(Error::Refused(
                "the path of this program has a line break".to_owned(),
            ));
        }
        Ok(match self {
            Self::Systemd => UNIT_FILE.replace("@PROGRAM@", &unit_word(program)),
            Self::Launchd => AGENT_FILE
                .replace("@PROGRAM@", &xml(program))
                .replace("@LOG@", &xml(log)),
        })
    }

    fn enable(self, places: &Places) -> Result<()> {
        match self {
            Self::Systemd => {
                run("systemctl", &["--user", "daemon-reload"])?;
                run("systemctl", &["--user", "enable", "--now", UNIT])
            }
            Self::Launchd => {
                let file = self.file(places);
                run(
                    "launchctl",
                    &["bootstrap", &domain(), &file.to_string_lossy()],
                )
            }
        }
    }
}

/// A word of `ExecStart`: in quotes, with `%` and `$` taken literally.
fn unit_word(text: &str) -> String {
    let text = text.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{}\"", text.replace('%', "%%").replace('$', "$$"))
}

fn xml(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn domain() -> String {
    format!("gui/{}", rustix::process::getuid().as_raw())
}

fn run(program: &str, args: &[&str]) -> Result<()> {
    let failed = |why: String| Error::Program {
        program: format!("{program} {}", args.join(" ")),
        why,
    };
    let out = Command::new(program)
        .args(args)
        .output()
        .map_err(|error| failed(error.to_string()))?;
    if out.status.success() {
        return Ok(());
    }
    Err(failed(
        String::from_utf8_lossy(&out.stderr).trim().to_owned(),
    ))
}

/// `install-service [--write] [--enable]`. Without a flag it only prints.
pub fn install(places: &Places, does_write: bool, does_enable: bool) -> Result<String> {
    let system = System::HERE;
    let program = env::current_exe()?;
    let text = system.text(&program.to_string_lossy(), &places.log().to_string_lossy())?;
    let file = system.file(places);
    if !does_write && !does_enable {
        return Ok(text);
    }
    yebisu_gallery::write(&file, text.as_bytes())?;
    places.prepare()?;
    if does_enable {
        system.enable(places)?;
        return Ok(format!("wrote {} and enabled it\n", file.display()));
    }
    Ok(format!(
        "wrote {}; nothing was enabled. To run it now and at every login:\n  {}\n",
        file.display(),
        match system {
            System::Systemd => format!("systemctl --user enable --now {UNIT}"),
            System::Launchd => format!("launchctl bootstrap {} {}", domain(), file.display()),
        }
    ))
}

/// Starts the service if the person installed and enabled it. Returns whether
/// the system took that on.
pub fn start(places: &Places) -> bool {
    let system = System::HERE;
    // The service runs with the usual places only.
    let is_usual = !["YEBISU_MODHOST_HOME", "YEBISU_APP_HOME", "YEBISU_PARTS"]
        .iter()
        .any(|name| env::var_os(name).is_some());
    let file = system.file(places);
    if !is_usual || !fs::exists(&file).unwrap_or(false) {
        return false;
    }
    match system {
        System::Systemd => {
            run("systemctl", &["--user", "is-enabled", "--quiet", UNIT]).is_ok()
                && run("systemctl", &["--user", "start", UNIT]).is_ok()
        }
        System::Launchd => {
            let target = format!("{}/{LABEL}", domain());
            run("launchctl", &["kickstart", &target]).is_ok()
        }
    }
}

#[cfg(test)]
#[path = "service_tests.rs"]
mod tests;
