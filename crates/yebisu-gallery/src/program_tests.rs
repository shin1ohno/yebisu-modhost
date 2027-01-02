use std::time::{Duration, Instant};

use super::*;
use crate::world::Test;

fn shell(script: &str, limit: Duration) -> Program<'static> {
    Program::new("sh", limit).args(["-c", script])
}

#[test]
fn it_says_why_a_program_failed() {
    let why = |script: &str| match shell(script, Duration::from_secs(10)).run() {
        Err(Error::Program { why, .. }) => why,
        other => format!("{other:?}"),
    };
    let git = "echo 'fatal: no such repository' >&2; echo >&2; echo 'and more.' >&2; exit 1";
    assert_eq!(why(git), "fatal: no such repository");
    assert_eq!(why("echo one >&2; echo two >&2; echo >&2; exit 1"), "two");
    assert_eq!(why("exit 3"), "failed");
    let nobody = Program::new("no-such-program", Duration::from_secs(1)).run();
    assert!(nobody.is_err_and(|error| error.to_string().contains("not installed")));
}

#[test]
fn a_program_and_its_helpers_end_in_time() -> Test {
    let start = Instant::now();
    let slow = shell("sleep 60 & sleep 60", Duration::from_millis(200)).run();
    assert!(slow.is_err());
    let watch = || Err(Error::Commit);
    let watched = shell("sleep 60", Duration::from_secs(60))
        .watch(&watch)
        .run();
    assert!(matches!(watched, Err(Error::Commit)));
    assert!(start.elapsed() < Duration::from_secs(20));
    // Nothing of this program's environment but the network's settings.
    assert_eq!(
        shell("echo $HOME", Duration::from_secs(10)).run()?.trim(),
        ""
    );
    Ok(())
}

#[test]
fn a_program_that_takes_all_memory_is_ended() {
    // One endless line, which `tail` has to keep.
    let mut hungry = shell(
        "head -c 400000000 /dev/zero | tail",
        Duration::from_secs(60),
    );
    hungry.most_memory = 50 << 20;
    let why = hungry.run().map_err(|error| error.to_string());
    assert!(
        why.as_ref().is_err_and(|why| why.contains("memory")),
        "{why:?}"
    );
}
