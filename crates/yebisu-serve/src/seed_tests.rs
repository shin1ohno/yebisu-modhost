use std::{error::Error, fs};

use super::seed;

#[test]
fn a_new_home_is_quiet_and_an_old_one_is_left_alone() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let home = folder.path().join("home");
    seed(&home, "0.1.21")?;
    let read = |name: &str| fs::read_to_string(home.join(name));
    assert!(read("settings.json")?.contains("\"updates\": \"off\""));
    assert!(read("settings.json")?.contains("\"telemetry\": false"));
    assert!(read("shared.json")?.contains("\"skipped\""));
    assert!(read("update-notes.json")?.contains("0.1.21"));

    fs::write(home.join("settings.json"), "{\"zoom\": 2}")?;
    seed(&home, "0.1.22")?;
    assert_eq!(read("settings.json")?, "{\"zoom\": 2}");
    assert!(read("update-notes.json")?.contains("0.1.21"));
    Ok(())
}
