//! A folder as the campaign's stand-ins write it.

use std::time::Duration;

use gpui::ClipboardEntry;
use serde_json::json;

use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

#[test]
fn what_was_copied_last_counts() -> Outcome {
    let folder = std::env::temp_dir().join(format!("yebisu-campaign-{}", std::process::id()));
    std::fs::create_dir_all(&folder)?;
    let file = folder.join("clipboard.json");
    let blob = folder.join("blob");
    assert!(newer_clipboard(&file, None).is_none());
    let write = |mime: &str, contents: &[u8]| {
        std::fs::write(&blob, contents)?;
        std::fs::write(&file, json!({"types": {mime: blob}}).to_string())
    };
    write("text/plain", "漢字".as_bytes())?;
    let text = |own| newer_clipboard(&file, own).and_then(|item| item.text());
    assert_eq!(text(None).as_deref(), Some("漢字"));
    let own = ClipboardItem::new_string("own".to_owned());
    let (before, after) = (
        SystemTime::UNIX_EPOCH,
        SystemTime::now() + Duration::from_secs(60),
    );
    assert_eq!(text(Some((&own, before))).as_deref(), Some("漢字"));
    assert_eq!(text(Some((&own, after))), None);

    write("image/png", b"\x89PNG")?;
    let item = newer_clipboard(&file, None).ok_or("no picture")?;
    let [ClipboardEntry::Image(image)] = item.entries() else {
        return Err("no picture".into());
    };
    assert_eq!(
        (image.format, image.bytes.as_slice()),
        (ImageFormat::Png, &b"\x89PNG"[..])
    );

    for broken in [
        "",
        "{",
        "[]",
        r#"{"types": 1}"#,
        r#"{"types": {"text/plain": "/no/such"}}"#,
    ] {
        std::fs::write(&file, broken)?;
        assert!(newer_clipboard(&file, None).is_none(), "{broken}");
    }
    std::fs::remove_dir_all(folder)?;
    Ok(())
}
