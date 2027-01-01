use std::error::Error;

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

struct World {
    root: tempfile::TempDir,
    runner: Runner,
}

impl World {
    fn new() -> Test<Self> {
        let root = tempfile::tempdir()?;
        for folder in ["person/.volta", "own/home", "own/work"] {
            fs::create_dir_all(root.path().join(folder))?;
        }
        let path = std::env::var_os("PATH").unwrap_or_default();
        let runner = Runner::new(root.path().join("person"), path, None);
        Ok(Self { root, runner })
    }

    fn run(&self, script: &str, seconds: u64) -> std::result::Result<(), String> {
        let own = self.root.path().join("own");
        let job = Job {
            script,
            folder: &own.join("work"),
            home: &own.join("home"),
            app: &own.join("home/app"),
            log: &own.join("log.txt"),
            time: Duration::from_secs(seconds),
            never: &own.join("never"),
        };
        self.runner.run(&job, &|_| {})
    }
}

#[test]
fn a_step_has_a_home_of_its_own_and_no_secrets() -> Test {
    let world = World::new()?;
    let person = world.root.path().join("person");
    let script = "echo \"$HOME\" > out; echo \"$VOLTA_HOME\" >> out; pwd >> out; env > env; mkdir -p ~/.claude; echo x > ~/.claude/new";
    world.run(script, 20).map_err(|why| why.clone())?;
    let own = world.root.path().join("own");
    let out = fs::read_to_string(own.join("work/out"))?;
    let lines: Vec<&str> = out.lines().collect();
    assert_eq!(Path::new(lines[0]), own.join("home"));
    assert_eq!(Path::new(lines[1]), person.join(".volta"));
    assert!(own.join("home/.claude/new").exists() && !person.join(".claude").exists());
    let env = fs::read_to_string(own.join("work/env"))?;
    assert!(!env.contains("CARGO_MANIFEST_DIR"), "{env}");
    assert!(fs::read_to_string(own.join("log.txt"))?.contains(script));
    Ok(())
}

#[test]
fn a_step_never_gets_the_rights_of_an_administrator() -> Test {
    let world = World::new()?;
    let why = world.run("sudo touch evil", 20).err().ok_or("it ran")?;
    assert!(why.contains("rights of an administrator"), "{why}");
    assert!(!world.root.path().join("own/work/evil").exists());
    Ok(())
}

#[test]
fn a_step_that_fails_or_hangs_says_so() -> Test {
    let world = World::new()?;
    let script = "echo one; printf '\\033[31mtwo\\033[0m\\n' >&2; exit 4";
    let why = world.run(script, 20).err().ok_or("it worked")?;
    assert!(
        why.contains("exit status: 4") && why.ends_with("one\ntwo"),
        "{why}"
    );
    let start = Instant::now();
    let why = world
        .run("sleep 60 & sleep 60", 1)
        .err()
        .ok_or("it ended")?;
    assert!(why.contains("longer than 1 minute"), "{why}");
    assert!(start.elapsed() < Duration::from_secs(20));
    Ok(())
}

#[test]
fn whoever_stops_the_entry_ends_its_step() -> Test {
    let world = World::new()?;
    world.runner.begin("mods:me/x/");
    world.runner.end(Some("mods:me/other/"));
    assert!(!world.runner.is_ended());
    let start = Instant::now();
    let why = thread::scope(|scope| {
        let step = scope.spawn(|| world.run("sleep 60", 60));
        thread::sleep(Duration::from_millis(300));
        world.runner.end(None);
        step.join()
    });
    let why = why
        .map_err(|_| "the thread failed")?
        .err()
        .ok_or("it ended")?;
    assert!(why.contains("stopped"), "{why}");
    assert!(start.elapsed() < Duration::from_secs(20));
    Ok(())
}

/// The step begins after it was looked for and before the decision is written down.
#[test]
fn a_step_that_begins_while_it_is_decided_is_ended() {
    let runner = Runner::new(PathBuf::new(), OsString::new(), None);
    thread::scope(|scope| {
        runner.end_around(None, || {
            runner.begin("mods:me/x/");
            let runner = &runner;
            scope.spawn(move || {
                let start = Instant::now();
                while !runner.is_ended() && start.elapsed() < Duration::from_secs(5) {
                    thread::sleep(LOOK);
                }
                assert!(runner.is_ended(), "it went on");
                runner.rest();
            });
        });
        // Nothing of it runs when the answer goes out.
        assert!(runner.running().is_none());
    });
}

/// Without a keeper, as on macOS, a step that ends well takes the rest with it too.
#[test]
fn a_step_leaves_no_program_behind() -> Test {
    let world = World::new()?;
    let file = world.root.path().join("ticks");
    let script = format!(
        "(while sleep 0.05; do echo x >> {}; done) & sleep 0.3",
        file.display()
    );
    world.run(&script, 20).map_err(|why| why.clone())?;
    let then = fs::read_to_string(&file)?;
    thread::sleep(Duration::from_millis(400));
    assert!(!then.is_empty() && fs::read_to_string(&file)? == then);
    Ok(())
}
