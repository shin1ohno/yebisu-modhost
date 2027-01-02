//! In a process of its own, because the change is for good.

use std::{os::unix::process::CommandExt, process::Command};

use super::*;

const ALONE: &str = "YEBISU_PRIORITY_TEST";

fn niceness(command: &mut Command) -> Option<i32> {
    // `nice` without a program says nothing on macOS.
    let script = "ps -o nice= -p $$; sh -c 'ps -o nice= -p $$; true'";
    let out = command.arg("-c").arg(script).output().ok()?;
    let text = String::from_utf8(out.stdout).ok()?;
    let mut lines = text.lines().map(|line| line.trim().parse().ok());
    let (first, second) = (lines.next()??, lines.next()??);
    (first == second).then_some(first)
}

#[test]
fn what_a_mod_starts_gives_way() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::var_os(ALONE).is_none() {
        let name = "priority::tests::what_a_mod_starts_gives_way";
        let status = Command::new(std::env::current_exe()?)
            .args(["--exact", name])
            .env(ALONE, "1")
            .status()?;
        assert!(status.success());
        return Ok(());
    }
    let own = niceness(&mut Command::new("sh")).ok_or("no answer")?;
    lower_children();
    // As Herdr starts what a mod asks for: with something to do before `exec`.
    let mut detached = Command::new("sh");
    // SAFETY: it does nothing.
    unsafe { detached.pre_exec(|| Ok(())) };
    let lowered = (own + LESS).min(19);
    assert_eq!(niceness(&mut detached), Some(lowered));
    // As it starts its core.
    assert_eq!(niceness(&mut Command::new("sh")), Some(own));
    Ok(())
}
