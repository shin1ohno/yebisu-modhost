//! Programs that an entry started, as far as only Linux can hold them: all of them end
//! with it, and none has more rights than the person.

#![cfg(target_os = "linux")]

mod support;

use std::{fs, time::Duration};

use support::{
    Host,
    client::Test,
    put,
    steps::{RUNS, begin, bring, entry, install, read, stop_all, until_made},
};

/// The stand-in. `yebisu-window` of the test host is a script that runs it.
#[test]
#[ignore = "is a program of the other tests"]
fn window_program() {
    if std::env::var_os("YEBISU_REMOTE").is_some()
        && let Err(error) = support::window::run()
    {
        eprintln!("the stand-in failed: {error}");
        std::process::exit(9);
    }
}

const LOADS: &str = "curl -s https://127.0.0.1:1/x\n";

/// Writes the time to a file as long as it runs, and starts itself anew when it is
/// told to end.
const AGAIN: &str = r#"import os, signal, sys, time
def told(*_):
    if os.fork() == 0:
        os.setsid()
        os.execv(sys.executable, [sys.executable] + sys.argv)
    os._exit(0)
signal.signal(signal.SIGTERM, told)
signal.pthread_sigmask(signal.SIG_UNBLOCK, [signal.SIGTERM])
end = float(sys.argv[2])
while time.time() < end:
    open(sys.argv[1], "a").write(f"{time.time()}\n")
    time.sleep(0.05)
"#;

/// Is another process after every look at it.
const HOPS: &str = r#"import os, signal, sys, time
signal.signal(signal.SIGTERM, signal.SIG_IGN)
end = float(sys.argv[2])
while time.time() < end:
    if os.fork():
        os._exit(0)
    os.setsid()
    open(sys.argv[1], "a").write("x")
    time.sleep(0.0005)
"#;

/// It says that it runs in a terminal of the core, has the core's name, or comes back.
#[test]
fn nothing_that_a_step_started_outlives_stop_all() -> Test {
    let mut host = Host::new()?;
    let top = host.folder.path().display().to_string();
    put(&host.path("again.py"), AGAIN)?;
    put(&host.path("hops.py"), HOPS)?;
    let script = format!(
        "{LOADS}T={top}; E=$(($(date +%s)+40))\n\
         loop='while [ $(date +%s) -lt '$E' ]; do date +%s.%N >> '$T'/tick-$0; sleep 0.05; done'\n\
         setsid sh -c \"$loop\" plain >/dev/null 2>&1 &\n\
         setsid python3 -I $T/again.py $T/tick-again $E >/dev/null 2>&1 &\n\
         setsid python3 -I $T/hops.py $T/tick-hops $E >/dev/null 2>&1 &\n\
         HC_TERMINAL_ID=x setsid sh -c \"$loop\" variable >/dev/null 2>&1 &\n\
         cp /bin/sh $T/hc; setsid $T/hc -c \"$loop\" name >/dev/null 2>&1 &\n\
         sleep 1; touch ~/.started; sleep 60\n"
    );
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", &script)])?;
    let mut client = host.attach()?;
    let card = install(&mut client, &key)?;
    begin(&mut client, 900, &key, &card)?;
    until_made(&host, &mut client, ".started")?;
    stop_all(&mut client)?;
    let now = || -> Vec<String> {
        let names = ["plain", "again", "hops", "variable", "name"];
        names
            .map(|name| read(&host.path(&format!("tick-{name}"))))
            .into()
    };
    let then = now();
    assert!(then.iter().all(|ticks| ticks.len() > 20), "{then:?}");
    std::thread::sleep(Duration::from_secs(2));
    assert!(now() == then, "something still runs");
    Ok(())
}

/// A step has the rights of the person, so it can end the program that keeps it together.
/// Its group and its mark tell what was in there.
#[test]
fn a_step_that_ends_its_keeper_is_ended_too() -> Test {
    let mut host = Host::new()?;
    let top = host.folder.path().display().to_string();
    put(&host.path("again.py"), AGAIN)?;
    let script = format!(
        "{LOADS}T={top}; E=$(($(date +%s)+40))\n\
         loop='while [ $(date +%s) -lt '$E' ]; do date +%s.%N >> '$T'/tick-$0; sleep 0.05; done'\n\
         env -u YEBISU_WINDOW_ID sh -c \"$loop\" group >/dev/null 2>&1 &\n\
         HC_TERMINAL_ID=x setsid sh -c \"$loop\" marked >/dev/null 2>&1 &\n\
         setsid python3 -I $T/again.py $T/tick-again $E >/dev/null 2>&1 &\n\
         sleep 1; p=$$; until tr '\\0' ' ' < /proc/$p/cmdline | grep -q ' keep-step '; do\n\
         p=$(cut -d')' -f2 /proc/$p/stat | cut -d' ' -f3); done\nkill -9 $p; sleep 30\n"
    );
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", &script)])?;
    let mut client = host.attach()?;
    let notes = bring(&mut client, &key)?;
    assert!(
        notes.iter().any(|note| note.contains("signal: 9")),
        "{notes:?}"
    );
    let now = || ["group", "marked", "again"].map(|name| read(&host.path(&format!("tick-{name}"))));
    let then = now();
    assert!(then.iter().all(|ticks| ticks.len() > 20), "{then:?}");
    std::thread::sleep(Duration::from_secs(1));
    assert!(now() == then, "something still runs");
    Ok(())
}

/// The window ends, as with every stop. What the person started in a terminal of a core
/// below it goes on, also what forbids looking at it, as a keeper of keys does. What
/// only claims to be of a terminal, or is called like the core, does not.
#[test]
fn only_what_runs_in_a_terminal_outlives_the_window() -> Test {
    use std::{io::Write, os::unix::fs::PermissionsExt, process::Command};
    let folder = tempfile::tempdir_in("/tmp")?;
    let top = folder.path();
    fs::set_permissions(top, fs::Permissions::from_mode(0o755))?;
    for name in ["herdr-core", "hc"] {
        fs::copy("/bin/bash", top.join(name))?;
    }
    let mut core = fs::OpenOptions::new()
        .append(true)
        .open(top.join("herdr-core"))?;
    core.write_all(b"HC_TERMINAL_ID")?;
    drop(core);
    put(&top.join("again.py"), AGAIN)?;
    put(
        &top.join("keys.py"),
        "import ctypes, os, sys, time\nctypes.CDLL(None).prctl(4, 0)\nif os.fork(): os._exit(0)\n\
         os.setsid(); open(sys.argv[1], 'w').write(str(os.getpid())); time.sleep(40)\n",
    )?;
    put(
        &top.join("terminal.sh"),
        "python3 -I keys.py keys\nsetsid sleep 40 & echo $! > apart\nsleep 40\n",
    )?;
    put(
        &top.join("window.sh"),
        "(exec ./herdr-core -c 'HC_TERMINAL_ID=t1 bash terminal.sh; true') & echo $! > core\n\
         HC_TERMINAL_ID=x setsid sleep 40 & echo $! > variable\n\
         setsid ./hc -c 'sleep 40; true' & echo $! > name\n\
         setsid python3 -I again.py again $(($(date +%s)+40)) &\nsleep 7\n",
    )?;
    let status = Command::new(env!("CARGO_BIN_EXE_yebisu-serve"))
        .args(["keep-window", "bash", "window.sh"])
        .env("YEBISU_WINDOW_ID", "ends-1")
        .current_dir(top)
        .status()?;
    assert!(status.success());
    let runs = |name: &str| {
        let id = read(&top.join(name));
        let state = read(&std::path::Path::new("/proc").join(id.trim()).join("stat"));
        !state.starts_with('<') && !state.contains(") Z ")
    };
    let names = ["core", "apart", "keys", "variable", "name"];
    let left = names.map(|name| (name, runs(name)));
    let ticks = read(&top.join("again"));
    std::thread::sleep(Duration::from_millis(500));
    let is_over = read(&top.join("again")) == ticks;
    for name in names.into_iter().filter(|name| runs(name)) {
        Command::new("kill")
            .arg(read(&top.join(name)).trim())
            .status()?;
    }
    let wanted = [true, true, true, false, false];
    assert_eq!(left.map(|(_, runs)| runs), wanted, "{left:?}");
    assert!(is_over && ticks.len() > 20, "it started itself anew");
    Ok(())
}

/// However `sudo` is called: the system gives no step more rights than it has.
#[test]
fn no_step_can_get_more_rights() -> Test {
    let mut host = Host::new()?;
    let script = format!("{LOADS}grep NoNewPrivs /proc/self/status > ~/.rights\n");
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", &script)])?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let rights = until_made(&host, &mut client, ".rights")?;
    assert_eq!(read(&rights), "NoNewPrivs:\t1\n");
    Ok(())
}

/// The window of the test host has another name, as where it is built from a checkout.
#[test]
fn a_step_finds_the_windows_herdr_app() -> Test {
    let mut host = Host::new()?;
    let script = format!(
        "{LOADS}command -v herdr-app >/dev/null && test -x ~/.local/bin/herdr-app || exit 3\n\
         tail -1 ~/.local/bin/herdr-app > ~/.found\n"
    );
    let key = entry(&mut host, "notes", RUNS, &[("install.sh", &script)])?;
    let mut client = host.attach()?;
    bring(&mut client, &key)?;
    let found = until_made(&host, &mut client, ".found")?;
    let program = host.state("window/herdr-app");
    assert_eq!(
        read(&found),
        format!("exec '{}' \"$@\"\n", program.display())
    );
    // It is none of the entry's own programs.
    assert!(!host.path("home/.local/bin/herdr-app").exists());
    assert!(!host.state("programs/herdr-app").exists());
    Ok(())
}
