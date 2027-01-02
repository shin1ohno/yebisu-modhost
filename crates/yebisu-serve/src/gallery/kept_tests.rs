use std::error::Error;

use serde_json::{Value, json};
use yebisu_gallery::setup::settings::Kind;

use super::{super::journal::Journal, *};

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

struct Home {
    root: tempfile::TempDir,
}

impl Home {
    fn new() -> Test<Self> {
        let root = tempfile::tempdir()?;
        for name in ["home", "setups/one", "setups/two"] {
            fs::create_dir_all(root.path().join(name))?;
        }
        fs::write(root.path().join("home/settings.json"), MINE)?;
        fs::write(root.path().join("home/deploy"), "mine\n")?;
        Ok(Self { root })
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn entry(&self, name: &str) -> PathBuf {
        self.root.path().join("setups").join(name)
    }

    /// A program and a status line of an entry.
    fn bring(&self, name: &str) -> Test {
        let folder = self.entry(name);
        fs::write(folder.join("tool"), format!("{name}\n"))?;
        let mut journal = Journal::open(&folder)?;
        let deploy = self.path("home/deploy");
        let old = fs::read_to_string(&deploy).ok();
        journal.put(&deploy, &folder.join("tool"), old.as_deref(), None)?;
        let line = json!({"type": "command", "command": format!("echo {name}")});
        journal.settle(&self.path("home/settings.json"), Kind::StatusLine, &line)?;
        Ok(())
    }

    fn take(&self, name: &str) -> Test<Vec<Stayed>> {
        Ok(Journal::open(&self.entry(name))?.take_back()?)
    }

    /// What the status line says.
    fn line(&self) -> Test<String> {
        let text = fs::read_to_string(self.path("home/settings.json"))?;
        let all: Value = serde_json::from_str(&text)?;
        let command = all["statusLine"]["command"].as_str().unwrap_or("true");
        let out = std::process::Command::new("sh")
            .args(["-c", command])
            .stdin(std::process::Stdio::null())
            .output()?;
        Ok(String::from_utf8(out.stdout)?)
    }

    fn change_line(&self) -> Test {
        let path = self.path("home/settings.json");
        let text = fs::read_to_string(&path)?.replace("\"sh ", "\"env X=1 sh ");
        Ok(fs::write(path, text)?)
    }
}

const MINE: &str = "{\"statusLine\": {\"type\": \"command\", \"command\": \"echo mine\"}}\n";

/// The person changed or deleted a file that the entry wrote over: what they had before is
/// kept, is named, and is there after every other thing that happens to the entry.
#[test]
fn what_cannot_come_back_is_kept_for_good() -> Test {
    for is_deleted in [false, true] {
        let home = Home::new()?;
        home.bring("one")?;
        for name in ["home/deploy", "home/settings.json"] {
            match is_deleted {
                true => fs::remove_file(home.path(name))?,
                false => fs::write(home.path(name), "other")?,
            }
        }
        let stayed = home.take("one")?;
        for (name, text) in [("deploy", "mine\n"), ("settings.json", MINE)] {
            let of_it = |one: &&Stayed| one.path.ends_with(name) && one.kept.is_some();
            let one = stayed.iter().find(of_it).ok_or("it is not told")?;
            let kept = one.kept.as_ref().ok_or("nothing is kept")?;
            assert_eq!(fs::read_to_string(kept)?, text);
            let told = one.told(false).ok_or("no words")?;
            assert!(told.contains(&*kept.to_string_lossy()), "{told}");
            // Also where the next version writes there again.
            let told = one.told(true).ok_or("no words")?;
            assert!(!told.contains("stays") && told.contains(&*kept.to_string_lossy()));
            // The same a second time takes no more room.
            let again = keep(&home.entry("one"), name, kept)?;
            assert_eq!(again, *kept);
        }
        clear(&home.entry("one"), &[])?;
        let kept = copies(&home.entry("one")).ok_or("the copies are gone")?;
        assert_eq!(fs::read_dir(kept)?.count(), 2);
    }
    Ok(())
}

#[test]
fn nothing_is_left_of_an_entry_that_changed_nothing_else() -> Test {
    let home = Home::new()?;
    home.bring("one")?;
    home.bring("two")?;
    for name in ["one", "two"] {
        assert_eq!(home.take(name)?, Vec::new());
        clear(&home.entry(name), &[])?;
        assert!(!home.entry(name).exists(), "{name}");
    }
    assert_eq!(fs::read_to_string(home.path("home/settings.json"))?, MINE);
    assert_eq!(fs::read_to_string(home.path("home/deploy"))?, "mine\n");
    Ok(())
}

/// The person built the script into a line of their own. It runs the one they had before.
#[test]
fn a_script_that_somebody_uses_is_never_deleted_or_changed() -> Test {
    let home = Home::new()?;
    home.bring("one")?;
    home.change_line()?;
    let stayed = home.take("one")?;
    let script = home.entry("one").join("both-status-lines.sh");
    assert!(
        stayed
            .iter()
            .any(|one| one.how == How::Line(script.clone())),
        "{stayed:?}"
    );
    clear(&home.entry("one"), &[])?;
    assert_eq!(home.line()?, "mine\none\n");
    // The line of the entry is in it already, so it comes in once.
    fs::create_dir_all(home.entry("one"))?;
    home.bring("one")?;
    assert_eq!(home.line()?, "mine\none\n");
    home.take("one")?;
    assert_eq!(home.line()?, "mine\none\n");
    // Somewhere else it is used too, so another line gets another script.
    let text = fs::read_to_string(&script)?;
    fs::write(
        home.path("home/settings.json"),
        MINE.replace("mine", "other"),
    )?;
    home.bring("one")?;
    assert_eq!(home.line()?, "other\none\n");
    assert_eq!(home.take("one")?, Vec::new());
    assert_eq!(home.line()?, "other\n");
    assert_eq!(fs::read_to_string(script)?, text);
    Ok(())
}

/// The script of the second entry runs that of the first one.
#[test]
fn a_script_that_another_one_runs_stays() -> Test {
    for order in [["one", "two"], ["two", "one"]] {
        let home = Home::new()?;
        home.bring("one")?;
        home.bring("two")?;
        home.change_line()?;
        assert_eq!(home.line()?, "mine\none\ntwo\n");
        for name in order {
            home.take(name)?;
            clear(&home.entry(name), &[])?;
            assert_eq!(home.line()?, "mine\none\ntwo\n", "{name} of {order:?}");
        }
    }
    Ok(())
}

/// Someone took the file away while two entries had it. Nothing makes an empty one.
#[test]
fn what_is_gone_does_not_come_back_empty() -> Test {
    let home = Home::new()?;
    home.bring("one")?;
    home.bring("two")?;
    fs::remove_file(home.path("home/deploy"))?;
    let stayed = home.take("one")?;
    assert!(!home.path("home/deploy").exists());
    let kept = stayed.iter().find_map(|one| one.kept.clone());
    assert_eq!(fs::read_to_string(kept.ok_or("not kept")?)?, "mine\n");
    Ok(())
}

/// A list that cannot be read, with the copies that only it names.
#[test]
fn a_list_that_is_put_aside_keeps_its_copies() -> Test {
    let home = Home::new()?;
    home.bring("one")?;
    let folder = home.entry("one");
    fs::write(folder.join("journal.json"), "[{\"file\": [1, 2]}]")?;
    let aside = Journal::put_aside(&folder)?;
    clear(&folder, &[])?;
    let texts = fs::read_dir(aside)?.flatten();
    let texts = texts.filter_map(|one| fs::read_to_string(one.path()).ok());
    assert!(texts.into_iter().any(|text| text == "mine\n"));
    Ok(())
}
