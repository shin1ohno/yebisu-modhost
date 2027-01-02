use std::{error::Error as Any, path::Path};

use super::*;

type Test = std::result::Result<(), Box<dyn Any>>;

fn places(home: &Path) -> Places {
    Places {
        home: home.to_owned(),
        state: home.join("state"),
        app: home.join("app"),
        parts: home.join("parts"),
    }
}

#[test]
fn a_unit_names_the_program_safely() -> Test {
    let text = System::Systemd.text("/opt/100% \"a\"/$x/yebisu-modhost", "/log")?;
    let line = r#"ExecStart="/opt/100%% \"a\"/$$x/yebisu-modhost" serve"#;
    assert!(text.lines().any(|other| other == line), "{text}");
    assert!(text.contains("KillMode=process"));
    assert!(
        System::Systemd
            .text("/a\nExecStart=/bin/evil", "/log")
            .is_err()
    );
    Ok(())
}

#[test]
fn an_agent_is_well_formed() -> Test {
    let text = System::Launchd.text("/opt/a & b/<c>", "/log")?;
    assert!(
        text.contains("<string>/opt/a &amp; b/&lt;c&gt;</string>"),
        "{text}"
    );
    assert!(!text.contains('@'));
    // A comment of XML may not hold two dashes.
    for comment in text.split("<!--").skip(1) {
        let inner = comment.split("-->").next().unwrap_or_default();
        assert!(!inner.contains("--"), "{inner}");
    }
    Ok(())
}

#[test]
fn files_go_where_the_system_looks() {
    let places = places(Path::new("/home/me"));
    let agent = System::Launchd.file(&places);
    assert_eq!(
        agent,
        Path::new("/home/me/Library/LaunchAgents/com.shin1ohno.yebisu-modhost.plist")
    );
    assert!(
        System::Systemd
            .file(&places)
            .ends_with("systemd/user/yebisu-modhost.service")
    );
}
