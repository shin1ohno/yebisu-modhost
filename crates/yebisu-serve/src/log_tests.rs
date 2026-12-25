use std::{error::Error, fs};

use super::Log;

#[test]
fn a_full_log_becomes_the_old_one() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let path = folder.path().join("a.log");
    let mut log = Log::new(path.clone());
    log.most = 40;
    for word in ["one", "two", "three"] {
        log.copy(format!("{word}{}\n", ".".repeat(20)).as_bytes());
    }
    assert!(fs::read_to_string(&path)?.starts_with("three"));
    assert!(fs::read_to_string(folder.path().join("a.log.old"))?.starts_with("one"));
    log.most = 1000;
    log.say("a\u{1b}[31m\nb");
    assert!(fs::read_to_string(&path)?.ends_with(" a [31m b\n"));
    Ok(())
}
