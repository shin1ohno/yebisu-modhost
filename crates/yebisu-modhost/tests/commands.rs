//! Which of its two halves the program gives a command to: the resident program
//! (yebisu-serve, with tests of its own) or the older runner of single mods.

use std::{error::Error, fs, process::Command};

type Test<T = ()> = Result<T, Box<dyn Error>>;

/// Runs the program in a home of its own and returns everything it said.
fn run(home: &std::path::Path, args: &[&str]) -> Test<(bool, String)> {
    let out = Command::new(env!("CARGO_BIN_EXE_yebisu-modhost"))
        .args(args)
        .env_clear()
        .env("HOME", home)
        .env("PATH", "/usr/bin:/bin")
        .env("YEBISU_PARTS", home.join("parts"))
        .output()?;
    let said = String::from_utf8([out.stdout, out.stderr].concat())?;
    Ok((out.status.success(), said))
}

#[test]
fn commands_go_to_the_half_that_knows_them() -> Test {
    let folder = tempfile::tempdir()?;
    let home = folder.path();
    fs::create_dir(home.join("parts"))?;
    fs::write(home.join("parts/yebisu-window"), "")?;

    let (is_fine, said) = run(home, &["install-service"])?;
    assert!(is_fine, "{said}");
    assert!(
        said.contains("yebisu-modhost") && said.contains("serve"),
        "{said}"
    );
    assert!(!home.join(".config").exists() && !home.join("Library").exists());

    // yebisu tells an old program by these two words.
    let (is_fine, said) = run(home, &["attach", "--proto", "3"])?;
    assert!(
        !is_fine && said.contains("speak") && said.contains("protocol"),
        "{said}"
    );
    let (is_fine, said) = run(home, &["status"])?;
    assert!(!is_fine && said.contains("does not run"), "{said}");

    let (is_fine, said) = run(home, &["attach", "--proto", "1"])?;
    assert!(!is_fine && said.contains("<isolated-home>"), "{said}");
    let (is_fine, said) = run(home, &[])?;
    assert!(
        !is_fine && said.contains("attach --proto 1") && said.contains("refresh"),
        "{said}"
    );
    Ok(())
}
