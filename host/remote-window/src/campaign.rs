//! The clipboard of a test campaign. Its own stand-ins for `pbcopy`, `wl-copy`
//! and the like do not ask the socket: they keep what was copied in a folder.
//! Only looked at while a tool that speaks lines is, or was last, attached.
//!
//! `$YEBISU_DEVICE_DIR`, or `$XDG_RUNTIME_DIR/yebisu-device`, has
//! `clip/clipboard.json`: `{"types": {"text/plain": "<path of the contents>"}}`.

use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    time::SystemTime,
};

use gpui::{ClipboardItem, Image, ImageFormat};
use serde_json::Value;

/// As much as the stand-ins keep of one copy.
pub(crate) const MAX_CONTENTS: u64 = 32 << 20;

/// `None` when there is no such folder.
pub(crate) fn clipboard_file() -> Option<PathBuf> {
    let folder = match std::env::var_os("YEBISU_DEVICE_DIR") {
        Some(folder) => PathBuf::from(folder),
        None => Path::new(&std::env::var_os("XDG_RUNTIME_DIR")?).join("yebisu-device"),
    };
    Some(folder.join("clip/clipboard.json"))
}

/// What the stand-ins copied after `own`, the app's last copy and when it was.
pub(crate) fn newer_clipboard(
    file: &Path,
    own: Option<(&ClipboardItem, SystemTime)>,
) -> Option<ClipboardItem> {
    let at = std::fs::metadata(file).ok()?.modified().ok()?;
    if own.is_some_and(|(_, own)| own >= at) {
        return None;
    }
    let value: Value = serde_json::from_slice(&read(file)?).ok()?;
    let kinds = value["types"].as_object()?;
    kinds.iter().find_map(|(mime, path)| {
        let path = Path::new(path.as_str()?);
        if !mime.starts_with("text/") {
            return picture(path, mime);
        }
        let text = String::from_utf8_lossy(&read(path)?).into_owned();
        // The tool hands the app's own copies over too; the original of those
        // knows more than its text.
        let known = own.and_then(|(item, _)| item.text()) == Some(text.clone());
        Some(match own {
            Some((item, _)) if known => item.clone(),
            _ => ClipboardItem::new_string(text),
        })
    })
}

/// A file as a picture on the clipboard, by the kind its writer says it has.
pub(crate) fn picture(path: &Path, mime: &str) -> Option<ClipboardItem> {
    let format = ImageFormat::from_mime_type(mime)?;
    let image = Image::from_bytes(format, read(path)?);
    Some(ClipboardItem::new_image(&image))
}

/// `None` also for what is too large, or no plain file.
fn read(path: &Path) -> Option<Vec<u8>> {
    let about = std::fs::metadata(path).ok()?;
    if !about.is_file() || about.len() > MAX_CONTENTS {
        return None;
    }
    let mut bytes = Vec::new();
    let file = File::open(path).ok()?;
    file.take(MAX_CONTENTS).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

#[cfg(test)]
#[path = "campaign_tests.rs"]
mod tests;
