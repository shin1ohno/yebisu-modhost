//! What a program reads from standard input or a file, as requests.

use std::{fs::OpenOptions, io::Write, os::unix::fs::OpenOptionsExt};

use crate::{
    Result,
    ask::{self, Request},
    osascript,
    programs::Input,
};

/// More text than a line of the socket takes; the real program may do better.
const MAX_TEXT: usize = 900 << 10;
pub const MAX_BYTES: u64 = 32 << 20;

/// `None` when it is nothing for the iPad.
pub fn requests(input: Input, bytes: &[u8]) -> Result<Option<Vec<Request>>> {
    if bytes.len() as u64 > MAX_BYTES {
        return Ok(None);
    }
    let text = |bytes: &[u8]| {
        let text = std::str::from_utf8(bytes).ok()?;
        (text.len() <= MAX_TEXT).then(|| text.to_owned())
    };
    let requests = match input {
        Input::Copy { trim, primary } => match (text(bytes), picture_type(bytes)) {
            (Some(mut text), _) => {
                if trim && text.ends_with('\n') {
                    text.pop();
                }
                vec![Request::Copy { text, primary }]
            }
            // `wl-copy < picture.png`
            (None, Some(mime)) if !primary => vec![copy_picture(bytes, mime)?],
            _ => return Ok(None),
        },
        Input::Picture { mime } => vec![copy_picture(bytes, &mime)?],
        Input::Script(arguments) => {
            let script = text(bytes);
            return Ok(script.and_then(|script| osascript::requests(&script, &arguments)));
        }
        Input::Message { title, tag } => {
            let Some(body) = text(bytes) else {
                return Ok(None);
            };
            let body = body.trim_end().to_owned();
            vec![Request::Notify { title, body, tag }]
        }
    };
    Ok(Some(requests))
}

/// The first bytes of what a clipboard may hold.
fn picture_type(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Some("image/webp"),
        _ => None,
    }
}

/// The window reads pictures from files. This one stands beside the socket,
/// where only this user looks, and the next picture takes its place.
fn copy_picture(bytes: &[u8], mime: &str) -> Result<Request> {
    let mut path = ask::socket()
        .ok_or(crate::Error::NotAttached)?
        .into_os_string();
    path.push(".picture");
    let mut fresh = path.clone();
    fresh.push(format!(".{}", std::process::id()));
    let mut options = OpenOptions::new();
    let mut file = options
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&fresh)?;
    let written = file
        .write_all(bytes)
        .and_then(|()| std::fs::rename(&fresh, &path));
    if let Err(error) = written {
        let _ = std::fs::remove_file(&fresh);
        return Err(error.into());
    }
    let path = std::path::absolute(path)?;
    Ok(Request::CopyFile {
        path: path.to_string_lossy().into_owned(),
        mime: mime.to_owned(),
    })
}
