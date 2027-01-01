use std::{env, error::Error, fs, os::unix::fs::PermissionsExt, path::Path};

use rustix::process::kill_process;

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

const LONG: Duration = Duration::from_secs(20);

/// A window whose program is a script. `$YEBISU_REMOTE` has to become a socket
/// before the window counts as ready, which python3 does.
fn window(root: &Path, script: &str) -> Test<Window> {
    let parts = root.join("parts");
    fs::create_dir_all(&parts)?;
    let program = parts.join("yebisu-window");
    fs::write(&program, format!("#!/bin/sh\n{script}\n"))?;
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755))?;
    let places = Places {
        home: root.to_owned(),
        state: root.join("state"),
        app: root.join("app"),
        parts,
    };
    places.prepare()?;
    let log = Arc::new(Log::new(places.log()));
    let path = env::var_os("PATH").unwrap_or_default();
    Ok(Window::new(&places, path, log))
}

const LISTEN: &str = "exec python3 -c 'import os,socket,time
s=socket.socket(socket.AF_UNIX); s.bind(os.environ[\"YEBISU_REMOTE\"]); s.listen(9); time.sleep(300)'";

fn is_ready(state: &State) -> bool {
    matches!(state, State::Ready(_))
}

/// Tools that look for Herdr find it, and mods can call it.
#[test]
fn the_window_has_herdrs_name() -> Test {
    let root = tempfile::tempdir()?;
    let said = root.path().join("said");
    let script = format!(
        "ps -ww -o comm= -p $$ > {0}.new; echo \"$0\" >> {0}.new
PATH=${{PATH##*:}}; command -v herdr-app >> {0}.new; /bin/mv {0}.new {0}; {LISTEN}",
        said.display()
    );
    let script = script.replace("exec python3", "PATH=/usr/bin:/usr/local/bin exec python3");
    let window = window(root.path(), &script)?;
    let program = root.path().join("state/window/herdr-app");
    // Of an earlier version.
    put_old(&program)?;
    let thread = window.start()?;
    assert_eq!(window.wait(LONG, is_ready), State::Ready(1));
    let said = fs::read_to_string(&said)?;
    let lines: Vec<_> = said.lines().collect();
    let [name, path, found] = lines.as_slice() else {
        return Err(said.into());
    };
    // macOS names the interpreter of a script.
    if cfg!(target_os = "linux") {
        assert_eq!(*name, "herdr-app");
    }
    assert_eq!(Path::new(path), program);
    assert_eq!(Path::new(found), program);
    window.end();
    thread.join().map_err(|_| "the thread failed")?;
    Ok(())
}

/// One that was installed with the name runs from where it was installed.
#[test]
fn an_installed_name_is_used_as_it_is() -> Test {
    let root = tempfile::tempdir()?;
    let window = window(root.path(), "exit 1")?;
    let places = &window.inner.places;
    assert_eq!(places.window(), root.path().join("parts/yebisu-window"));
    let program = root.path().join("parts/window/herdr-app");
    put_old(&program)?;
    assert_eq!(places.window(), program);
    assert_eq!(places.name_window()?, program);
    assert!(!root.path().join("state/window").exists());
    Ok(())
}

fn put_old(program: &Path) -> Test {
    fs::create_dir_all(program.parent().ok_or("no folder")?)?;
    Ok(fs::write(program, "#!/bin/sh\nexit 1\n")?)
}

/// Whether this test program started it and it still runs. Of its mark only Linux
/// tells.
fn is_ours(id: Pid) -> Test<bool> {
    let id = id.as_raw_nonzero().to_string();
    let out = Command::new("ps")
        .args(["-o", "ppid=", "-p", &id])
        .output()?;
    let parent = String::from_utf8(out.stdout)?;
    Ok(parent.trim() == std::process::id().to_string())
}

#[test]
fn a_window_that_ends_starts_again_and_ends_when_told() -> Test {
    let root = tempfile::tempdir()?;
    let runs = root.path().join("runs");
    // Each run writes down its own number.
    let script = format!("echo $$ >> {}\n{LISTEN}", runs.display());
    let window = window(root.path(), &script)?;
    let thread = window.start()?;
    assert_eq!(window.wait(LONG, is_ready), State::Ready(1));
    assert!(window.connect().is_some());

    // Killed from outside: the script's own process, and only while it is ours.
    let last = || -> Test<Pid> {
        let runs = fs::read_to_string(&runs)?;
        let id = runs.lines().last().ok_or("it did not run")?.parse()?;
        Pid::from_raw(id).ok_or_else(|| "no process".into())
    };
    let first = last()?;
    assert!(is_ours(first)?);
    kill_process(first, Signal::KILL)?;
    let again = |state: &State| *state == State::Ready(2);
    assert_eq!(window.wait(LONG, again), State::Ready(2));

    // Held for the gallery: nothing runs meanwhile.
    let second = last()?;
    assert!(second != first && is_ours(second)?);
    let running = window.hold(|| processes::started_by(None, &window.mark(2)));
    assert_eq!(running, Vec::new());
    assert!(!is_ours(second)?);
    let again = |state: &State| *state == State::Ready(3);
    assert_eq!(window.wait(LONG, again), State::Ready(3));

    window.end();
    thread.join().map_err(|_| "the thread failed")?;
    assert_eq!(window.state(), State::Over);
    assert_eq!(processes::started_by(None, &window.mark(3)), Vec::new());
    assert_eq!(fs::read_to_string(&runs)?.lines().count(), 3);
    Ok(())
}

/// What a mod started goes with the window too if it ended the keeper by force: what is in
/// the group of that, and what has the mark.
#[cfg(target_os = "linux")]
#[test]
fn a_window_that_loses_its_keeper_leaves_nothing() -> Test {
    let root = tempfile::tempdir()?;
    let keeper = root.path().join("keeper");
    fs::write(&keeper, "#!/bin/sh\nshift\n\"$@\" &\nwait\n")?;
    fs::set_permissions(&keeper, fs::Permissions::from_mode(0o755))?;
    let file = |name: &str| root.path().join(name);
    let ticks = |name: &str| {
        let file = file(name);
        format!("while sleep 0.05; do echo x >> {}; done", file.display())
    };
    let script = format!(
        "[ -e {0} ] && {{ {LISTEN}; }}\ntouch {0}\n(env -u {MARK} sh -c '{1}' &)\n\
         setsid sh -c '{2}' &\nsleep 0.4; kill -9 $PPID; {LISTEN}",
        file("again").display(),
        ticks("group"),
        ticks("marked"),
    );
    let window = window(root.path(), &script)?.kept_by(keeper);
    let thread = window.start()?;
    assert_eq!(
        window.wait(LONG, |state| *state == State::Ready(2)),
        State::Ready(2)
    );
    let read = || ["group", "marked"].map(|name| fs::read_to_string(file(name)));
    let then = read().map(std::result::Result::unwrap_or_default);
    thread::sleep(Duration::from_millis(400));
    assert!(then.iter().all(|ticks| !ticks.is_empty()), "{then:?}");
    assert_eq!(read().map(std::result::Result::unwrap_or_default), then);
    window.end();
    thread.join().map_err(|_| "the thread failed")?;
    Ok(())
}

#[test]
fn one_that_ends_at_once_is_given_up_until_someone_asks() -> Test {
    let root = tempfile::tempdir()?;
    let script = format!("echo run >> {}/runs; exit 3", root.path().display());
    let window = window(root.path(), &script)?;
    let thread = window.start()?;
    let given_up = |state: &State| matches!(state, State::GivenUp(_));
    let State::GivenUp(why) = window.wait(LONG, given_up) else {
        return Err("it was not given up".into());
    };
    assert!(why.contains("exit status: 3"), "{why}");
    let runs = || fs::read_to_string(root.path().join("runs")).map(|text| text.lines().count());
    assert_eq!(runs()?, MOST_ENDS);
    window.ask();
    window.wait(LONG, |state| !given_up(state));
    window.wait(LONG, given_up);
    assert_eq!(runs()?, 2 * MOST_ENDS);
    window.end();
    thread.join().map_err(|_| "the thread failed")?;
    Ok(())
}

#[test]
fn waits_grow_and_old_ends_are_forgotten() {
    let mut ends = Ends::default();
    let start = Instant::now();
    let waits: Vec<_> = (0..MOST_ENDS).map(|_| ends.add(start)).collect();
    let millis: Vec<_> = waits
        .iter()
        .map(|wait| wait.map(|wait| wait.as_millis()))
        .collect();
    assert_eq!(millis, [Some(100), Some(300), Some(900), Some(2700), None]);
    assert!(ends.add(start + ENDS_TIME * 2).is_some());
}
