//! Parts of the gallery's pictures, for a client that asks while no window is
//! there to answer.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use yebisu_scene_wire::HostControl;

/// Base64 makes four bytes of three, and the message holds 64 KiB.
const PART_BYTES: u64 = 45_000;

/// Answers `fetch` for a file directly in `folder`.
pub fn content(id: u32, path: &str, offset: u64, folder: &Path) -> HostControl {
    let (total, data, error) = match read_part(Path::new(path), offset, folder) {
        Ok((total, bytes)) => (total, STANDARD.encode(bytes), String::new()),
        Err(error) => (0, String::new(), error.to_string()),
    };
    HostControl::Content {
        id,
        offset,
        total,
        data,
        error,
    }
}

fn read_part(path: &Path, offset: u64, folder: &Path) -> std::io::Result<(u64, Vec<u8>)> {
    let is_plain = path.parent() == Some(folder) && path.file_name().is_some();
    if !is_plain || !std::fs::symlink_metadata(path)?.is_file() {
        return Err(std::io::Error::other(
            "no window is there to read this file",
        ));
    }
    let mut file = File::open(path)?;
    let total = file.metadata()?.len();
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(PART_BYTES).read_to_end(&mut bytes)?;
    Ok((total, bytes))
}

#[cfg(test)]
#[path = "contents_tests.rs"]
mod tests;
