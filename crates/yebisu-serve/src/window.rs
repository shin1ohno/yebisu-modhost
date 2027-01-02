//! Keeps `yebisu-window` running: starts it, starts it again when it ends, but not
//! for ever, and holds it still while the gallery takes code away from it.

use std::{
    collections::VecDeque,
    ffi::OsString,
    os::unix::{
        net::UnixStream,
        process::{CommandExt, ExitStatusExt},
    },
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::{
        Arc, Condvar, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

use rustix::process::{Pid, Signal, kill_process_group};

use crate::{
    Result,
    herdr::Herdr,
    log::Log,
    places::Places,
    processes::{self, MARK, Process},
};

/// More ends than this within the time, and it stays down until someone asks.
const MOST_ENDS: usize = 5;
const ENDS_TIME: Duration = Duration::from_secs(120);
/// A window that ran for so long starts again at once.
const HEALTHY: Duration = Duration::from_secs(20);
/// Herdr saves its documents and closes its mods, which can take 10 s.
const QUIT_TIME: Duration = Duration::from_secs(12);
/// How often it is asked whether it still answers, and how long it may not.
const PROBE: Duration = Duration::from_secs(15);
const HUNG: Duration = Duration::from_secs(75);
const LOOK: Duration = Duration::from_millis(50);
/// How long a window has that lost its keeper.
const FORCED: Duration = Duration::from_millis(500);
/// As good as; `Instant` cannot add much more.
const FOR_EVER: Duration = Duration::from_secs(365 * 24 * 60 * 60);

/// Variables that would lead Herdr to a screen, another session or an update.
const REMOVED: [&str; 13] = [
    "DISPLAY",
    "HC_SCOPE",
    "HC_SESSION",
    "HC_SOCKET",
    "HC_TERMINAL_ID",
    "HC_TERMINAL_SOCKET",
    "HERDR_APP_BENCH",
    "HERDR_APP_NO_SOUND",
    "HERDR_APP_RELEASE",
    "HERDR_RELEASES_URL",
    "HERDR_TELEMETRY_URL",
    "WAYLAND_DISPLAY",
    "YEBISU_REQUESTS",
];

static WINDOWS: AtomicU64 = AtomicU64::new(0);

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum State {
    /// It starts or ends: something of it runs, but it does not listen.
    #[default]
    Changing,
    /// It listens. The number tells one start from the next.
    Ready(u64),
    /// Nothing of it runs. It is started again soon, or the gallery holds it.
    Down,
    /// It ended too often. The text says how.
    GivenUp(String),
    /// The resident program ends.
    Over,
}

#[derive(Default)]
struct Shared {
    state: State,
    /// How many want it to be down.
    holds: usize,
    /// Someone asked for it after it was given up.
    is_asked_for: bool,
    is_over: bool,
}

struct Inner {
    /// Tells it from other windows of this process, which only tests have.
    number: u64,
    places: Places,
    /// Where programs are looked for, without the shims.
    path: OsString,
    log: Arc<Log>,
    /// The program that holds the window's processes together, where that is possible.
    keeper: Option<PathBuf>,
    shared: Mutex<Shared>,
    changed: Condvar,
}

/// Cheap to clone; all clones are the same window.
#[derive(Clone)]
pub struct Window {
    inner: Arc<Inner>,
    pub herdr: Herdr,
}

impl Window {
    pub fn new(places: &Places, path: OsString, log: Arc<Log>) -> Self {
        Self {
            herdr: Herdr::new(places.control_socket()),
            inner: Arc::new(Inner {
                number: WINDOWS.fetch_add(1, Ordering::Relaxed),
                places: places.clone(),
                path,
                log,
                keeper: None,
                shared: Mutex::default(),
                changed: Condvar::new(),
            }),
        }
    }

    /// With a [keeper](crate::keeper), which is a command of this program. Call it
    /// before there is a clone.
    #[cfg(target_os = "linux")]
    pub fn kept_by(mut self, program: PathBuf) -> Self {
        if let Some(inner) = Arc::get_mut(&mut self.inner) {
            inner.keeper = Some(program);
        }
        self
    }

    /// Runs it from now on, on a thread of its own.
    pub fn start(&self) -> Result<thread::JoinHandle<()>> {
        let window = self.clone();
        let thread = thread::Builder::new().name("yebisu-window".to_owned());
        Ok(thread.spawn(move || window.keep())?)
    }

    fn shared(&self) -> MutexGuard<'_, Shared> {
        self.inner
            .shared
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn set(&self, state: State) {
        self.shared().state = state;
        self.inner.changed.notify_all();
    }

    pub fn state(&self) -> State {
        self.shared().state.clone()
    }

    /// A connection to it, if it listens.
    pub fn connect(&self) -> Option<UnixStream> {
        matches!(self.state(), State::Ready(_))
            .then(|| UnixStream::connect(self.inner.places.window_socket()).ok())?
    }

    /// Waits until `is` holds, or for the given time. Returns the state then.
    pub fn wait(&self, time: Duration, is: impl Fn(&State) -> bool) -> State {
        let end = Instant::now() + time;
        let mut shared = self.shared();
        while !is(&shared.state) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            shared = self
                .inner
                .changed
                .wait_timeout(shared, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
        shared.state.clone()
    }

    /// Someone wants to see it: one that was given up gets another chance.
    pub fn ask(&self) {
        self.shared().is_asked_for = true;
        self.inner.changed.notify_all();
    }

    /// Does `work` while the window and everything its mods started is ended,
    /// and lets it start again.
    pub fn hold<T>(&self, work: impl FnOnce() -> T) -> T {
        struct Hold<'a>(&'a Window);
        impl Drop for Hold<'_> {
            fn drop(&mut self) {
                let mut shared = self.0.shared();
                shared.holds -= 1;
                shared.is_asked_for = true;
                drop(shared);
                self.0.inner.changed.notify_all();
            }
        }
        self.shared().holds += 1;
        self.inner.changed.notify_all();
        let _hold = Hold(self);
        self.wait(FOR_EVER, |state| {
            matches!(state, State::Down | State::GivenUp(_) | State::Over)
        });
        work()
    }

    /// Ends it for good. The thread of [`start`](Self::start) returns then.
    pub fn end(&self) {
        self.shared().is_over = true;
        self.inner.changed.notify_all();
    }

    fn is_wanted(&self) -> bool {
        let shared = self.shared();
        shared.holds == 0 && !shared.is_over
    }

    fn keep(&self) {
        let log = &self.inner.log;
        let mut ends = Ends::default();
        let mut count = 0;
        loop {
            self.set(State::Down);
            self.wait_for_change(FOR_EVER, |shared| shared.holds == 0);
            {
                // In one step, or a hold could begin between the look and the start.
                let mut shared = self.shared();
                if shared.is_over {
                    shared.state = State::Over;
                    self.inner.changed.notify_all();
                    return;
                }
                if shared.holds > 0 {
                    continue;
                }
                shared.state = State::Changing;
            }
            self.inner.changed.notify_all();
            count += 1;
            let started = Instant::now();
            let why = match self.spawn(count) {
                Ok(child) => self.watch(child, count),
                Err(error) => Some(format!("cannot start: {error}")),
            };
            let Some(why) = why else {
                ends = Ends::default();
                continue;
            };
            log.say(format!("the window ended by itself: {why}"));
            if started.elapsed() > HEALTHY {
                ends = Ends::default();
            }
            match ends.add(Instant::now()) {
                Some(pause) => {
                    self.set(State::Down);
                    self.wait_for_change(pause, |shared| shared.holds > 0);
                }
                None => {
                    let text = format!("Herdr's window ended {MOST_ENDS} times in a row: {why}");
                    log.say(&text);
                    self.shared().is_asked_for = false;
                    self.set(State::GivenUp(text));
                    self.wait_for_change(FOR_EVER, |shared| {
                        shared.is_asked_for || shared.holds > 0
                    });
                    ends = Ends::default();
                }
            }
        }
    }

    fn wait_for_change(&self, time: Duration, is: impl Fn(&Shared) -> bool) {
        let end = Instant::now() + time;
        let mut shared = self.shared();
        while !shared.is_over && !is(&shared) {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            shared = self
                .inner
                .changed
                .wait_timeout(shared, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        }
    }

    /// Names one start of this window, and no other of this computer.
    fn mark(&self, count: u64) -> String {
        format!("{}-{}-{count}", std::process::id(), self.inner.number)
    }

    fn spawn(&self, count: u64) -> Result<Child> {
        let places = &self.inner.places;
        // A mod can start the app anew as a program of its own.
        self.dismiss_strangers();
        let _ = std::fs::remove_file(places.window_socket());
        std::fs::create_dir_all(&places.app)?;
        let python = crate::gallery::python_folders(places);
        let mut path = OsString::from(places.shims());
        path.push(":");
        path.push(&self.inner.path);
        // What steps of entries installed never takes the place of the person's.
        path.push(":");
        path.push(places.programs());
        let program = places.name_window()?;
        // Mods call `herdr-app`. The person's own goes first, if there is one.
        if let Some(folder) = program.parent() {
            path.push(":");
            path.push(folder);
        }
        let mut command = match &self.inner.keeper {
            #[cfg(target_os = "linux")]
            Some(keeper) => {
                let mut command = Command::new(keeper);
                command.arg(crate::keeper::COMMAND).arg(&program);
                command
            }
            _ => Command::new(&program),
        };
        for name in REMOVED {
            command.env_remove(name);
        }
        command
            .env("DO_NOT_TRACK", "1")
            .env("HERDR_APP_HOME", &places.app)
            .env("HERDR_APP_LOG", "warn,herdr_app=info")
            .env("HERDR_APP_NO_UPDATE", "1")
            .env("HERDR_TELEMETRY", "0")
            .env("PATH", path)
            .env("YEBISU_REMOTE", places.window_socket())
            .env(
                "PYTHONPATH",
                std::env::join_paths(python).unwrap_or_default(),
            )
            .env(MARK, self.mark(count))
            .current_dir(&places.home)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0);
        let mut child = command.spawn()?;
        let out = child
            .stdout
            .take()
            .map(|out| Box::new(out) as Box<dyn std::io::Read + Send>);
        let errors = child
            .stderr
            .take()
            .map(|out| Box::new(out) as Box<dyn std::io::Read + Send>);
        let log = Arc::new(Log::new(places.window_log()));
        for from in [out, errors].into_iter().flatten() {
            let log = log.clone();
            thread::spawn(move || log.copy(from));
        }
        Ok(child)
    }

    /// Ends an app that holds this home and is not ours.
    fn dismiss_strangers(&self) {
        let start = Instant::now();
        while self.herdr.quit().is_ok() && start.elapsed() < QUIT_TIME {
            thread::sleep(LOOK * 10);
        }
    }

    /// Waits for its end. Returns why it ended, or nothing if that was wanted.
    fn watch(&self, mut child: Child, count: u64) -> Option<String> {
        let id = i32::try_from(child.id()).ok();
        let mark = self.mark(count);
        let mut below = Vec::new();
        let mut answered: Option<Instant> = None;
        let mut probed = Instant::now();
        let mut is_ready = false;
        let mut was_forced = false;
        let why = loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    was_forced = status.signal().is_some();
                    break Some(status.to_string());
                }
                Err(error) => break Some(error.to_string()),
                Ok(None) => {}
            }
            if !self.is_wanted() {
                below = self.seen_below(id, &mark);
                below.extend(self.quit(&mut child, id, &mark));
                break None;
            }
            if !is_ready && UnixStream::connect(self.inner.places.window_socket()).is_ok() {
                is_ready = true;
                self.set(State::Ready(count));
            }
            if probed.elapsed() > PROBE {
                below = self.seen_below(id, &mark);
                if self.herdr.shown().is_ok() {
                    answered = Some(Instant::now());
                }
                probed = Instant::now();
                // Before its first answer it may show the setup of a core, which
                // answers nothing.
                if answered.is_some_and(|last| last.elapsed() > HUNG) {
                    below = self.seen_below(id, &mark);
                    below.extend(self.quit(&mut child, id, &mark));
                    break Some("it did not answer any more".to_owned());
                }
            }
            thread::sleep(LOOK);
        };
        // At once: ending the others takes a moment, and nobody may take it for
        // ready meanwhile. It is down only when all of them have ended.
        self.set(State::Changing);
        // Those seen below it while it ran, and those that have the mark. Its own
        // number may be somebody else's by now.
        below.extend(processes::started_by(None, &mark));
        if let Some(id) = id.filter(|_| was_forced) {
            // A mod can end the keeper, which then takes nothing with it. The core has a
            // group of its own.
            processes::end_group(id, FORCED);
        }
        processes::end(&below);
        processes::end_found(|| processes::started_by(None, &mark));
        why
    }

    /// What the window started, as far as a look tells. A keeper knows better what
    /// of it is the person's, so then only what has the mark.
    fn seen_below(&self, id: Option<i32>, mark: &str) -> Vec<Process> {
        processes::started_by(id.filter(|_| self.inner.keeper.is_none()), mark)
    }

    /// Ends it. Returns what may be left of it, which is nothing unless it had to
    /// be forced.
    fn quit(&self, child: &mut Child, id: Option<i32>, mark: &str) -> Vec<Process> {
        self.set(State::Changing);
        let has_ended = |child: &mut Child, time: Duration| {
            let start = Instant::now();
            while start.elapsed() < time {
                if !matches!(child.try_wait(), Ok(None)) {
                    return true;
                }
                thread::sleep(LOOK);
            }
            false
        };
        let was_told = self.herdr.quit().is_ok();
        if was_told && has_ended(child, QUIT_TIME) {
            return Vec::new();
        }
        let signal = |signal: Signal| {
            if let Some(group) = id.and_then(Pid::from_raw) {
                let _ = kill_process_group(group, signal);
            }
        };
        signal(Signal::TERM);
        // A keeper forces the window by itself and then ends the rest.
        let is_kept = self.inner.keeper.is_some();
        if has_ended(child, Duration::from_secs(if is_kept { 8 } else { 2 })) {
            return Vec::new();
        }
        let left = processes::started_by(id, mark);
        signal(Signal::KILL);
        has_ended(child, Duration::from_secs(2));
        left
    }
}

/// How often it ended by itself of late.
#[derive(Default)]
struct Ends(VecDeque<Instant>);

impl Ends {
    /// How long to wait before the next start; nothing when that is enough.
    fn add(&mut self, now: Instant) -> Option<Duration> {
        self.0.push_back(now);
        while self
            .0
            .front()
            .is_some_and(|first| now.duration_since(*first) > ENDS_TIME)
        {
            self.0.pop_front();
        }
        let count = self.0.len();
        (count < MOST_ENDS).then(|| Duration::from_millis(100 * 3_u64.pow(count as u32 - 1)))
    }
}

#[cfg(test)]
#[path = "window_tests.rs"]
mod tests;
