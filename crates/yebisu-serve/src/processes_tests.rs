use std::{
    error::Error,
    os::unix::process::CommandExt,
    process::{Command, Stdio},
    time::{Duration, Instant},
};

use super::*;

fn process(id: i32, parent: i32) -> Process {
    Process {
        id,
        parent,
        started: "x".to_owned(),
        session: id,
        file: PathBuf::new(),
        is_core: false,
        terminal: None,
        is_marked: false,
        is_open: true,
    }
}

#[test]
fn the_core_and_its_terminals_stay() {
    let mut core = process(20, 10);
    core.is_core = true;
    let mut adopted = process(40, 1);
    adopted.is_marked = true;
    // A terminal has the window's mark too, because the core has it.
    let mut terminal = process(21, 20);
    terminal.is_marked = true;
    core.is_marked = true;
    let all = vec![
        process(10, 1),
        process(11, 10),
        process(12, 11),
        core,
        terminal,
        process(22, 21),
        process(30, 1),
        adopted,
        process(41, 40),
    ];
    let ids = |window| -> Vec<i32> {
        let chosen = select(window, all.clone());
        chosen.iter().map(|process| process.id).collect()
    };
    assert_eq!(ids(Some(10)), [11, 12, 40, 41]);
    // The first process has everybody below it: only the mark counts then.
    for nobody in [
        None,
        Some(1),
        Some(0),
        Some(-1),
        i32::try_from(std::process::id()).ok(),
    ] {
        assert_eq!(ids(nobody), [40, 41], "{nobody:?}");
    }
}

#[test]
fn nobody_elses_process_is_ever_ended() {
    let own = i32::try_from(std::process::id()).unwrap_or_default();
    for id in [-1, 0, 1, own, parent().unwrap_or_default()] {
        assert!(!is_window(id), "{id}");
        assert_eq!(still_running(&process(id, 1)), None, "{id}");
    }
    // Its number was given to another process meanwhile.
    assert_eq!(still_running(&process(own + 1, 1)), None);
    assert_eq!(started_by(Some(own), ""), Vec::new());
}

#[test]
fn a_line_of_ps_is_read() -> Result<(), &'static str> {
    let line = |program: &str| format!("  812     1 Ss   Fri Dec 25 09:30:00 2026     {program}");
    let process = read_line(&line("/opt/herdr/herdr-core")).ok_or("not read")?;
    assert_eq!((process.id, process.parent), (812, 1));
    assert_eq!(process.started, "Fri Dec 25 09:30:00 2026");
    assert!(process.is_core);
    // Where Herdr's installer puts it on macOS.
    let bundle = "/Users/me/.local/share/herdr-core/Herdr Core.app/Contents/MacOS/herdr-core";
    assert!(read_line(&line(bundle)).ok_or("not read")?.is_core);
    for other in ["-zsh", "/Users/me/herdr-core/node", "/opt/hc/a program"] {
        let process = read_line(&line(other)).ok_or("not read")?;
        assert!(!process.is_core, "{other}");
    }
    let zombie = "812 1 Z Fri Dec 25 09:30:00 2026 (sleep)";
    assert_eq!(read_line(zombie), None);
    assert!(is_core("/opt/hc") && !is_core("/opt/hcx"));
    Ok(())
}

/// A shell that is called like the core would outlive everything.
#[test]
fn a_name_alone_makes_no_core() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let (fake, real) = (root.path().join("hc"), root.path().join("herdr-core"));
    std::fs::write(&fake, "a shell")?;
    std::fs::write(&real, "a program with HC_TERMINAL_ID in it")?;
    let of = |file: &Path| Process {
        file: file.to_owned(),
        is_core: true,
        ..process(1, 1)
    };
    // One that cannot be read may be the core.
    let mut all = [of(&fake), of(&real), of(Path::new("/nowhere/hc"))];
    sure(all.iter_mut());
    assert_eq!(all.map(|one| one.is_core), [false, true, true]);
    Ok(())
}

#[test]
fn programs_in_a_group_of_their_own_are_ended() -> Result<(), Box<dyn Error>> {
    // A shell that starts a sleeper and ends: nobody but the mark knows it.
    let mark = format!("test-{}", std::process::id());
    let mut shell = Command::new("sh")
        .args(["-c", "sleep 300 & sleep 300; true"])
        .env(MARK, &mark)
        .stdin(Stdio::null())
        .process_group(0)
        .spawn()?;
    let id = Some(i32::try_from(shell.id())?);
    let start = Instant::now();
    let mut found = Vec::new();
    while found.len() < 2 && start.elapsed() < Duration::from_secs(10) {
        found = started_by(id, &mark);
        std::thread::sleep(Duration::from_millis(20));
    }
    assert_eq!(found.len(), 2, "{found:?}");
    shell.kill()?;
    shell.wait()?;
    end(&found);
    assert_eq!(started_by(None, &mark), Vec::new());
    Ok(())
}

/// What stands for the core below. The program of these tests has the name of the
/// core's variable in it, as the real one has.
#[cfg(target_os = "macos")]
#[test]
#[ignore = "is a program of the next test"]
fn core_program() -> Result<(), Box<dyn Error>> {
    Command::new("sleep").arg("300").status()?;
    Ok(())
}

/// A program with a name and a folder like the core's, and one below it.
#[cfg(target_os = "macos")]
#[test]
fn the_core_is_known_by_its_name_whatever_its_folder() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let folder = root.path().join("Herdr Core.app/Contents/MacOS");
    std::fs::create_dir_all(&folder)?;
    let program = folder.join("herdr-core");
    std::os::unix::fs::symlink(std::env::current_exe()?, &program)?;
    let mut window = Command::new("sh")
        .args(["-c", "\"$0\" --exact \"$1\" --ignored & sleep 300; true"])
        .arg(&program)
        .arg("processes::tests::core_program")
        .stdout(Stdio::null())
        .process_group(0)
        .spawn()?;
    let id = i32::try_from(window.id())?;
    let core_and_child = || {
        let all = all("");
        let core = all.iter().find(|one| one.parent == id && one.is_core)?;
        let child = all.iter().find(|one| one.parent == core.id)?;
        Some(vec![core.clone(), child.clone()])
    };
    let start = Instant::now();
    let (mut core, mut found) = (None, Vec::new());
    while (core.is_none() || found.is_empty()) && start.elapsed() < Duration::from_secs(10) {
        std::thread::sleep(Duration::from_millis(20));
        core = core_and_child();
        found = started_by(Some(id), "a mark");
    }
    window.kill()?;
    window.wait()?;
    let core = core.ok_or("the core was not seen")?;
    end(&core);
    end(&found);
    // The sleeper beside the core, nothing else.
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(!core.contains(&found[0]), "{found:?}");
    Ok(())
}

#[cfg(target_os = "linux")]
#[test]
fn what_runs_in_a_terminal_stays() -> Result<(), Box<dyn Error>> {
    let mark = format!("terminal-{}", std::process::id());
    let mut in_terminal = Command::new("sleep")
        .arg("300")
        .env(MARK, &mark)
        .env("HC_TERMINAL_ID", "t1")
        .process_group(0)
        .spawn()?;
    let mut of_mod = Command::new("sleep")
        .arg("300")
        .env(MARK, &mark)
        .process_group(0)
        .spawn()?;
    let wanted = i32::try_from(of_mod.id())?;
    let start = Instant::now();
    let mut found = Vec::new();
    while found.is_empty() && start.elapsed() < Duration::from_secs(10) {
        found = started_by(None, &mark);
        std::thread::sleep(Duration::from_millis(20));
    }
    let ids: Vec<i32> = found.iter().map(|process| process.id).collect();
    for child in [&mut in_terminal, &mut of_mod] {
        child.kill()?;
        child.wait()?;
    }
    assert_eq!(ids, [wanted]);
    Ok(())
}
