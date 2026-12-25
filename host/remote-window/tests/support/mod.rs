//! Shared by the tests: the app in a process of its own, and a client.

pub mod app;
pub mod client;

use std::{
    os::unix::net::UnixStream,
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};

use yebisu_scene_wire::Viewport;

pub use client::{Client, Outcome, TIME};

pub const VIEWPORT: Viewport = Viewport {
    width: 1600,
    height: 1200,
    scale: 2.0,
};

/// The app in a process of its own, listening on a socket.
pub struct Host {
    pub path: PathBuf,
    child: Child,
}

impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_file(&self.path);
    }
}

impl Host {
    /// Runs the ignored test `the_app` of this very program.
    pub fn start(name: &str) -> Outcome<Self> {
        let id = std::process::id();
        let path = std::env::temp_dir().join(format!("yebisu-app-{name}-{id}"));
        let _ = std::fs::remove_file(&path);
        let child = Command::new(std::env::current_exe()?)
            .args(["the_app", "--exact", "--ignored", "--nocapture"])
            .env(yebisu_remote_window::SOCKET_VARIABLE, &path)
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .spawn()?;
        let host = Self { path, child };
        let end = Instant::now() + TIME;
        while UnixStream::connect(&host.path).is_err() {
            if Instant::now() > end {
                return Err("the app does not listen".into());
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        Ok(host)
    }

    pub fn attach(&self) -> Outcome<Client> {
        Client::attach(&self.path, VIEWPORT)
    }

    pub fn has_ended(&mut self) -> Outcome<bool> {
        Ok(self.child.try_wait()?.is_some())
    }
}
