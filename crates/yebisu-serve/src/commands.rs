//! The commands of the resident program.

use std::{
    ffi::{OsStr, OsString},
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Write},
    os::unix::{fs::OpenOptionsExt, net::UnixStream},
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex, atomic::AtomicU64, atomic::AtomicUsize, mpsc::sync_channel},
    thread,
    time::Duration,
};

use rustix::fs::{FlockOperation, flock};
use signal_hook::{
    consts::{SIGHUP, SIGINT, SIGTERM},
    iterator::Signals,
};
use yebisu_gallery::tools::Programs;

#[cfg(target_os = "linux")]
use crate::keeper;
use crate::{
    Error, Result,
    attach::attach,
    gallery::{Desk, Gallery, Reader, Runner, Setups, prepare, refresh},
    house::{END_TIME, House, listen},
    log::Log,
    picture::Album,
    places::Places,
    seed, service, shell,
    window::Window,
};

pub const USAGE: &str = "\
usage: yebisu-modhost attach [--proto 2]
         relay a client on standard input and output to the resident program,
         and start it when none runs
       yebisu-modhost serve
         be the resident program: keep Herdr's windows for the iPad
       yebisu-modhost status | stop
         ask the running one, or end it
       yebisu-modhost install-service [--write] [--enable]
         print the systemd unit or launchd agent; --write puts it where the
         system looks for it, --enable also starts it now and at every login
       yebisu-modhost refresh [--most <count>] [--sandbox <program>] [<key> ...]
         ask for a newer index of the gallery and try new entries";

/// The protocol of docs/remote-scene.md in yebisu.
const PROTOCOL: &str = "2";

/// Whether these arguments are for this crate. The older runner has the others.
pub fn knows(args: &[String]) -> bool {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    match words.as_slice() {
        ["attach", "--proto", "1", ..] => false,
        #[cfg(target_os = "linux")]
        [keeper::COMMAND | keeper::STEP, ..] => true,
        [first, ..] => [
            "attach",
            "help",
            "install-service",
            "refresh",
            "serve",
            "status",
            "stop",
        ]
        .contains(first),
        [] => false,
    }
}

pub fn run(args: &[String]) -> Result<()> {
    let words: Vec<&str> = args.iter().map(String::as_str).collect();
    let usage = |why: &str| Error::Usage(why.to_owned());
    match words.as_slice() {
        ["attach"] | ["attach", "--proto", PROTOCOL] => attach(&Places::find()?),
        ["attach", "--proto", other] => Err(Error::Protocol((*other).to_owned())),
        ["serve"] => serve(&Places::find()?),
        ["serve", "--apart"] => {
            // Not in the session of the login that started it.
            let _ = rustix::process::setsid();
            serve(&Places::find()?)
        }
        [asked @ ("status" | "stop")] => {
            let answer = ask(&Places::find()?, asked)?;
            print(&answer)
        }
        ["install-service", flags @ ..] => {
            if let Some(other) = flags
                .iter()
                .find(|flag| !["--write", "--enable"].contains(*flag))
            {
                return Err(usage(&format!("unknown option {other}")));
            }
            let has = |flag: &str| flags.contains(&flag);
            print(&service::install(
                &Places::find()?,
                has("--write"),
                has("--enable"),
            )?)
        }
        ["refresh", rest @ ..] => {
            let options = refresh_options(rest)?;
            renew(&Places::find()?, options)
        }
        #[cfg(target_os = "linux")]
        [keeper::COMMAND, program, args @ ..] => std::process::exit(keeper::keep(program, args)?),
        #[cfg(target_os = "linux")]
        [keeper::STEP, program, args @ ..] => std::process::exit(keeper::step(program, args)?),
        ["help"] => print(&format!("{USAGE}\n")),
        _ => Err(usage("unknown command")),
    }
}

/// Without a panic when nobody reads.
fn print(text: &str) -> Result<()> {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes())?;
    Ok(out.flush()?)
}

struct Refresh {
    most: usize,
    sandbox: Option<PathBuf>,
    keys: Vec<String>,
}

fn refresh_options(words: &[&str]) -> Result<Refresh> {
    let mut options = Refresh {
        most: refresh::USUAL,
        sandbox: None,
        keys: Vec::new(),
    };
    let mut words = words.iter();
    while let Some(word) = words.next() {
        let mut value = || {
            let value = words.next().copied();
            value.ok_or_else(|| Error::Usage(format!("{word} needs a value")))
        };
        match *word {
            "--most" => {
                let count = value()?;
                let wrong = || Error::Usage(format!("{count} is no count"));
                options.most = count.parse().map_err(|_| wrong())?;
            }
            "--sandbox" => options.sandbox = Some(std::path::absolute(value()?)?),
            option if option.starts_with('-') => {
                return Err(Error::Usage(format!("unknown option {option}")));
            }
            key => options.keys.push(key.to_owned()),
        }
    }
    Ok(options)
}

fn renew(places: &Places, options: Refresh) -> Result<()> {
    places.prepare()?;
    let path = shell::path(&places.home);
    let reader = Reader::new(places, Programs::new(&path), &herdr_version(places))?;
    let isolation = refresh::isolation(options.sandbox.as_deref(), &path);
    let say = |line: &str| {
        let _ = print(&format!("{line}\n"));
    };
    if isolation.is_none() {
        say("no isolation on this host, so new entries are read and not run");
    }
    let options = refresh::Options {
        most: options.most,
        keys: options.keys,
        isolation,
    };
    let count = refresh::refresh(places, &reader, &options, &say)?;
    say(&format!("tried {count}"));
    Ok(())
}

fn ask(places: &Places, what: &str) -> Result<String> {
    let stream = UnixStream::connect(places.serve_socket());
    let mut stream =
        stream.map_err(|_| Error::Refused("yebisu-modhost does not run".to_owned()))?;
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    stream.write_all(format!("{{\"serve\": \"{what}\"}}\n").as_bytes())?;
    let mut line = String::new();
    let mut from = BufReader::new(stream);
    from.read_line(&mut line)?;
    if what == "stop" {
        // Until the program has ended. macOS refuses this if it has already.
        let _ = from.get_ref().set_read_timeout(Some(END_TIME));
        from.read_line(&mut line)?;
    }
    Ok(line)
}

/// One resident program for each user. The lock goes with the process.
fn lock(places: &Places) -> Result<File> {
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .mode(0o600)
        .open(places.lock())?;
    flock(&file, FlockOperation::NonBlockingLockExclusive).map_err(|_| Error::Running)?;
    Ok(file)
}

/// `herdr-app 0.1.21` is `0.1.21`.
pub fn herdr_version(places: &Places) -> String {
    let out = Command::new(places.window()).arg("--version").output();
    let out = out.map(|out| out.stdout).unwrap_or_default();
    let line = String::from_utf8_lossy(&out);
    let word = line.split_whitespace().last().unwrap_or_default();
    word.chars().take(40).collect()
}

/// The same with the window's program at its end, which has the name `herdr-app`. So
/// steps find it as mods do, and the person's own goes first, if there is one.
fn with_herdr(path: &OsStr, places: &Places, log: &Log) -> OsString {
    let mut all = path.to_owned();
    match places.name_window() {
        Ok(program) => {
            if let Some(folder) = program.parent() {
                all.push(":");
                all.push(folder);
            }
        }
        // The window says so too, when it starts.
        Err(error) => log.say(format!("steps do not find herdr-app: {error}")),
    }
    all
}

fn serve(places: &Places) -> Result<()> {
    places.prepare()?;
    let _lock = lock(places)?;
    // Listens first, so that a client that came with the start waits here.
    let listener = listen(places)?;
    let log = Arc::new(Log::new(places.log()));
    let version = herdr_version(places);
    log.say(format!("starts with herdr-app {version}"));
    let (over, end) = sync_channel(1);
    let mut signals = Signals::new([SIGTERM, SIGINT, SIGHUP])?;
    let signalled = over.clone();
    thread::spawn(move || {
        for _ in signals.forever() {
            let _ = signalled.try_send(());
        }
    });

    let path: OsString = shell::path(&places.home);
    seed::seed(&places.app, &version)?;
    let window = Window::new(places, path.clone(), log.clone());
    #[cfg(target_os = "linux")]
    let window = window.kept_by(std::env::current_exe()?);
    let reader = Reader::new(places, Programs::new(&path), &version)?;
    let keeper = cfg!(target_os = "linux").then(std::env::current_exe);
    let runner = Runner::new(
        places.home.clone(),
        with_herdr(&path, places, &log),
        keeper.transpose()?,
    );
    // What is in the person's home folder from before is started with them too.
    prepare(places)?;
    let setups = Setups::new(places, Programs::new(&path), runner);
    let gallery = Gallery::new(places, reader, window.clone(), log.clone(), setups);
    let gallery = Arc::new(gallery);
    gallery.repair()?;
    let kept = window.start()?;
    let house = Arc::new(House {
        places: places.clone(),
        window: window.clone(),
        desk: Desk::open(gallery)?,
        album: Album::default(),
        herdr: version,
        log: log.clone(),
        over,
        current: Mutex::default(),
        last_id: AtomicU64::default(),
        strangers: AtomicUsize::default(),
    });
    let door = house.clone();
    thread::Builder::new()
        .name("yebisu-listen".to_owned())
        .spawn(move || door.open(&listener))?;

    let _ = end.recv();
    log.say("ends");
    // No new client; the ones here hear that the stream ends.
    let _ = std::fs::remove_file(places.serve_socket());
    window.end();
    let _ = kept.join();
    Ok(())
}
