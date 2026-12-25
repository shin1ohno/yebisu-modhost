//! Where the resident program keeps what. Nothing depends on variables that
//! differ between a login over SSH and a service, or `attach` would not find the
//! `serve` that runs.

use std::{
    env,
    fs::{self, DirBuilder, Permissions},
    os::unix::fs::{DirBuilderExt, PermissionsExt},
    path::{Path, PathBuf},
};

use crate::{Error, Result};

/// The program with Herdr's windows.
pub const WINDOW: &str = "yebisu-window";
/// The longest path of a socket: 104 bytes on macOS with the final zero.
const MOST_SOCKET: usize = 103;

#[derive(Clone, Debug)]
pub struct Places {
    /// The person's.
    pub home: PathBuf,
    /// Everything of the resident program; `YEBISU_MODHOST_HOME` moves it.
    pub state: PathBuf,
    /// Herdr's app home for the iPad's windows, apart from the one of the
    /// desktop app. Mods may only read files below the person's home, so it has
    /// to lie there. `YEBISU_APP_HOME` moves it.
    pub app: PathBuf,
    /// `yebisu-window`, the folder `shims` and Herdr's folder `defaults`;
    /// `YEBISU_PARTS` names another one.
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
        let parts = near.iter().find(|folder| folder.join(WINDOW).is_file());
        Ok(Self {
            state: state.unwrap_or_else(|| home.join(".local/state/yebisu-modhost")),
            app: app.unwrap_or_else(|| home.join(".config/herdr-app-ipad")),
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

    pub fn window(&self) -> PathBuf {
        self.parts.join(WINDOW)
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

    pub fn pictures(&self) -> PathBuf {
        self.state.join("pictures")
    }
}
