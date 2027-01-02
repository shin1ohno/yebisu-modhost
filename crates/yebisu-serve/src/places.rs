//! Where the resident program keeps what. Nothing depends on variables that
//! differ between a login over SSH and a service, or `attach` would not find the
//! `serve` that runs.

use std::{
    env,
    fs::{self, DirBuilder, Permissions},
    io,
    os::unix::fs::{DirBuilderExt, PermissionsExt, symlink},
    path::{Path, PathBuf},
};

use yebisu_gallery::setup::settings::app_home::IPADS;

use crate::{Error, Result};

/// The program with Herdr's windows.
pub const WINDOW: &str = "yebisu-window";
/// The same under Herdr's own name, alone in its folder. Mods and the tools they
/// start know the app by the name of its process, for example to tell whether the
/// person or an agent asks.
const NAMED: &str = "window/herdr-app";
/// The longest path of a socket: 104 bytes on macOS with the final zero.
const MOST_SOCKET: usize = 103;

#[derive(Clone, Debug)]
pub struct Places {
    /// The person's.
    pub home: PathBuf,
    /// Everything of the resident program; `YEBISU_MODHOST_HOME` moves it.
    pub state: PathBuf,
    /// Herdr's app home for the iPad's windows, apart from the one of the
    /// desktop app, also where there is none of that. Mods may only read files below the
    /// person's home, so it has to lie there. `YEBISU_APP_HOME` moves it.
    pub app: PathBuf,
    /// The window as `window/herdr-app` or `yebisu-window`, the folder `shims` and
    /// Herdr's folder `defaults`; `YEBISU_PARTS` names another one.
    pub parts: PathBuf,
}

fn variable(name: &str) -> Option<PathBuf> {
    env::var_os(name)
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

/// Where the parts may lie, seen from the program itself.
fn parts_near(program: &Path) -> Vec<PathBuf> {
    let Some(folder) = program.parent() else {
        return Vec::new();
    };
    let mut near = vec![folder.join("../lib/yebisu-modhost"), folder.to_owned()];
    // Built from a checkout: `target/release/yebisu-modhost` and `host/target`.
    near.push(folder.join("../../host/target"));
    near
}

impl Places {
    pub fn find() -> Result<Self> {
        let home = variable("HOME").ok_or(Error::Home)?;
        let state = variable("YEBISU_MODHOST_HOME");
        let app = variable("YEBISU_APP_HOME");
        let program = env::current_exe()?;
        let near = match variable("YEBISU_PARTS") {
            Some(parts) => vec![parts],
            None => parts_near(&program.canonicalize().unwrap_or(program)),
        };
        let has_window = |folder: &&PathBuf| {
            let names = [NAMED, WINDOW];
            names.iter().any(|name| folder.join(name).is_file())
        };
        let parts = near.iter().find(has_window);
        Ok(Self {
            state: state.unwrap_or_else(|| home.join(".local/state/yebisu-modhost")),
            app: app.unwrap_or_else(|| home.join(IPADS)),
            parts: parts.cloned().ok_or(Error::Parts(near))?,
            home,
        })
    }

    /// Makes the folder of the state, for this user only.
    pub fn prepare(&self) -> Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&self.state)?;
        fs::set_permissions(&self.state, Permissions::from_mode(0o700))?;
        for socket in [
            self.serve_socket(),
            self.window_socket(),
            self.control_socket(),
        ] {
            if socket.as_os_str().len() > MOST_SOCKET {
                return Err(Error::SocketPath(socket));
            }
        }
        Ok(())
    }

    pub fn serve_socket(&self) -> PathBuf {
        self.state.join("serve.sock")
    }

    pub fn lock(&self) -> PathBuf {
        self.state.join("serve.lock")
    }

    /// Where `yebisu-window` waits for its client.
    pub fn window_socket(&self) -> PathBuf {
        self.state.join("window.sock")
    }

    /// Where Herdr takes commands.
    pub fn control_socket(&self) -> PathBuf {
        self.app.join("herdr-app.sock")
    }

    pub fn log(&self) -> PathBuf {
        self.state.join("serve.log")
    }

    pub fn window_log(&self) -> PathBuf {
        self.state.join("window.log")
    }

    /// The window's program as it was installed.
    pub fn window(&self) -> PathBuf {
        let named = self.parts.join(NAMED);
        if named.is_file() {
            return named;
        }
        self.parts.join(WINDOW)
    }

    /// What the process of the window is called. Some tools also look whether the
    /// program lies where programs are installed, so the parts' own goes first.
    pub fn herdr_program(&self) -> PathBuf {
        let window = self.window();
        if window.ends_with(NAMED) {
            return window;
        }
        self.state.join(NAMED)
    }

    /// Sees to it that [`herdr_program`](Self::herdr_program) is there. If the parts
    /// have no such name, the state gets one for the same file, so also what the
    /// system says about the process has it; where the parts lie on another disk or
    /// belong to someone else, it is a link.
    pub fn name_window(&self) -> Result<PathBuf> {
        let name = self.herdr_program();
        if name.starts_with(&self.parts) {
            return Ok(name);
        }
        if let Some(folder) = name.parent() {
            fs::create_dir_all(folder)?;
        }
        // The parts may be newer than at the last start.
        match fs::remove_file(&name) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error.into()),
            _ => {}
        }
        let program = self.window().canonicalize()?;
        fs::hard_link(&program, &name).or_else(|_| symlink(&program, &name))?;
        Ok(name)
    }

    pub fn shims(&self) -> PathBuf {
        self.parts.join("shims")
    }

    pub fn defaults(&self) -> PathBuf {
        self.parts.join("defaults")
    }

    pub fn index(&self) -> PathBuf {
        self.state.join("index")
    }

    pub fn store(&self) -> PathBuf {
        self.state.join("commits")
    }

    pub fn gallery_state(&self) -> PathBuf {
        self.state.join("gallery.json")
    }

    pub fn tries(&self) -> PathBuf {
        self.state.join("tries.json")
    }

    /// What steps of the entries made, a folder for each entry.
    pub fn setups(&self) -> PathBuf {
        self.state.join("setups")
    }

    /// Programs that such steps installed. Mods find them by their name.
    pub fn programs(&self) -> PathBuf {
        self.state.join("programs")
    }

    /// A small program of ours that starts another one for the iPad's window.
    pub fn for_ipad(&self) -> PathBuf {
        self.state.join("for-ipad")
    }

    /// The same for Herdr's own program, which has its name.
    pub fn herdr_for_ipad(&self) -> PathBuf {
        self.state.join("ipad/herdr-app")
    }

    /// Where a path of the home folder that the steps of entries have is here. Only
    /// Herdr's folder can lie somewhere else.
    pub fn real(&self, below: &str) -> PathBuf {
        match below.strip_prefix(IPADS) {
            Some("") => self.app.clone(),
            Some(rest) if rest.starts_with('/') => self.app.join(&rest[1..]),
            _ => self.home.join(below),
        }
    }

    pub fn pictures(&self) -> PathBuf {
        self.state.join("pictures")
    }
}
