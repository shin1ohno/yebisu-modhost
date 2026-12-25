//! `yebisu-modhost attach`: standard input and output of an SSH command, relayed to
//! the resident program, which is started when none runs.

use std::{
    env,
    ffi::OsString,
    fs::OpenOptions,
    io::{Read, Write, stdin, stdout},
    net::Shutdown,
    os::unix::{fs::OpenOptionsExt, net::UnixStream},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use crate::{Error, Result, places::Places, service};

const PATIENCE: Duration = Duration::from_secs(20);

/// What a login leaves in the environment that is no business of a program
/// which outlives it. Everything a terminal of Herdr or this session's agent
/// adds is left out too.
const KEPT: [&str; 27] = [
    "ALL_PROXY",
    "HOME",
    "HTTPS_PROXY",
    "HTTP_PROXY",
    "LANG",
    "LANGUAGE",
    "LOGNAME",
    "NIX_PATH",
    "NO_PROXY",
    "PATH",
    "SHELL",
    "SSL_CERT_DIR",
    "SSL_CERT_FILE",
    "TMPDIR",
    "TZ",
    "USER",
    "XDG_CACHE_HOME",
    "XDG_CONFIG_DIRS",
    "XDG_CONFIG_HOME",
    "XDG_DATA_DIRS",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "XDG_STATE_HOME",
    "all_proxy",
    "http_proxy",
    "https_proxy",
    "no_proxy",
];

fn is_kept(name: &str) -> bool {
    KEPT.contains(&name) || name.starts_with("LC_") || name.starts_with("YEBISU_")
}

/// Relays until either side ends.
pub fn attach(places: &Places) -> Result<()> {
    places.prepare()?;
    let socket = connect(places)?;
    let mut to = socket.try_clone()?;
    thread::Builder::new()
        .name("yebisu-input".to_owned())
        .spawn(move || {
            let _ = copy(&mut stdin().lock(), &mut to);
            // The client is gone; what is on its way to it does not matter.
            let _ = to.shutdown(Shutdown::Both);
        })?;
    let mut from = socket;
    copy(&mut from, &mut stdout().lock())
}

/// Passes on what comes at once, however little it is.
fn copy(from: &mut impl Read, to: &mut impl Write) -> Result<()> {
    let mut buffer = vec![0; 64 << 10];
    loop {
        match from.read(&mut buffer) {
            Ok(0) => return Ok(()),
            Ok(count) => {
                to.write_all(buffer.get(..count).unwrap_or_default())?;
                to.flush()?;
            }
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
}

/// A connection to the resident program, started if there is none.
fn connect(places: &Places) -> Result<UnixStream> {
    let path = places.serve_socket();
    if let Ok(stream) = UnixStream::connect(&path) {
        return Ok(stream);
    }
    if !service::start(places) {
        start(places)?;
    }
    let started = Instant::now();
    loop {
        if let Ok(stream) = UnixStream::connect(&path) {
            return Ok(stream);
        }
        if started.elapsed() > PATIENCE {
            return Err(Error::NotStarted(places.log()));
        }
        thread::sleep(Duration::from_millis(30));
    }
}

/// Starts it apart from this login. If two do so at once, the second one ends.
fn start(places: &Places) -> Result<()> {
    let log = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(places.log())?;
    let variables: Vec<(OsString, OsString)> = env::vars_os()
        .filter(|(name, _)| name.to_str().is_some_and(is_kept))
        .collect();
    Command::new(env::current_exe()?)
        .args(["serve", "--apart"])
        .env_clear()
        .envs(variables)
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .spawn()?;
    Ok(())
}
