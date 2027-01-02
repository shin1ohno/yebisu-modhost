use std::error::Error;

use serde_json::json;

use super::*;

type Test<T = ()> = std::result::Result<T, Box<dyn Error>>;

fn hook(name: &str) -> Value {
    json!({"Stop": [{"hooks": [{"type": "command", "command": name}]}]})
}

/// The script of the second entry saw the hook of the first one. That goes, the person
/// changes something, and then the second one goes too: nothing of either is left.
#[test]
fn a_script_brings_nothing_of_another_entry() -> Test {
    for (mine, both_have) in [
        (json!({"mine": 1}), false),
        (json!({"mine": 1, "hooks": hook("mine")}), false),
        // Both bring the same hook, and it goes with the last of them.
        (json!({"mine": 1}), true),
    ] {
        let root = tempfile::tempdir()?;
        let path = root.path().join("settings.json");
        fs::write(&path, format!("{mine:#}\n"))?;
        let entry = |name: &str| root.path().join("setups").join(name);
        for name in ["one", "two"] {
            fs::create_dir_all(entry(name))?;
        }
        let now = || -> Test<Value> { Ok(serde_json::from_str(&fs::read_to_string(&path)?)?) };
        let change = |name: &str| -> Test {
            let mut all = now()?;
            all[name] = true.into();
            Ok(fs::write(&path, format!("{all:#}\n"))?)
        };
        Journal::open(&entry("one"))?.settle(&path, Kind::Hooks, &hook("one"))?;
        let seen = fs::read_to_string(&path)?;
        let mut made = now()?;
        let of_script = hook(if both_have { "one" } else { "two" });
        if !both_have {
            let all = made["hooks"]["Stop"].as_array_mut().ok_or("no hooks")?;
            all.extend(of_script["Stop"].as_array().into_iter().flatten().cloned());
        }
        let seen = if both_have { "{}\n" } else { &seen };
        let made = match both_have {
            true => json!({ "hooks": of_script }).to_string(),
            false => made.to_string(),
        };
        let file = entry("two").join("new");
        fs::write(&file, &made)?;
        if both_have {
            fs::write(&file, fs::read_to_string(&path)?)?;
        }
        let old = fs::read_to_string(&path)?;
        let mut two = Journal::open(&entry("two"))?;
        two.put(&path, &file, Some(&old), Some([seen, &made]))?;

        change("since")?;
        assert_eq!(Journal::open(&entry("one"))?.take_back()?, Vec::new());
        let text = now()?.to_string();
        assert_eq!(text.contains("\"one\""), both_have, "{text}");
        change("then")?;
        assert_eq!(Journal::open(&entry("two"))?.take_back()?, Vec::new());
        let mut wanted = mine.clone();
        wanted["since"] = true.into();
        wanted["then"] = true.into();
        assert_eq!(now()?, wanted);
    }
    Ok(())
}
