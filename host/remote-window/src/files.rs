//! The host's folders and files for the client: the pages of a file picker, and
//! contents in parts that fit into a control message.

use std::{
    fs::File,
    io::{Read, Seek, SeekFrom},
    path::Path,
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use yebisu_scene_wire::{FolderEntry, FolderPage, HostControl, limits::MAX_CONTROL_MESSAGE};

/// JSON of the entries of one page; the rest of the message fits beside it.
const PAGE_BYTES: usize = MAX_CONTROL_MESSAGE / 4 * 3;
const PAGE_ENTRIES: usize = 500;
/// Bytes of a file in one message: base64 makes four of three.
const PART_BYTES: u64 = 45_000;

/// Answers `fetch`.
pub(crate) fn content(id: u32, path: &str, offset: u64) -> HostControl {
    let (total, data, error) = match read_part(Path::new(path), offset) {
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

fn read_part(path: &Path, offset: u64) -> std::io::Result<(u64, Vec<u8>)> {
    // Opening a pipe could wait for ever, and a device has no end.
    let about = std::fs::metadata(path)?;
    if !path.is_absolute() || !about.is_file() {
        return Err(std::io::Error::other("not a file"));
    }
    let mut file = File::open(path)?;
    file.seek(SeekFrom::Start(offset))?;
    let mut bytes = Vec::new();
    file.take(PART_BYTES).read_to_end(&mut bytes)?;
    Ok((about.len(), bytes))
}

/// Entries of a folder from `offset` on, as many as fit into a message. Names
/// that are not UTF-8 cannot be told to the client and are left out.
pub(crate) fn page(path: &Path, offset: u32) -> FolderPage {
    let parent = path.parent().and_then(Path::to_str).map(str::to_owned);
    let page = FolderPage {
        path: path.to_string_lossy().into_owned(),
        parent,
        offset,
        ..FolderPage::default()
    };
    if !path.is_absolute() {
        return FolderPage {
            error: "Not an absolute path.".to_owned(),
            ..page
        };
    }
    let entries = match std::fs::read_dir(path) {
        Ok(entries) => entries,
        Err(error) => {
            return FolderPage {
                error: error.to_string(),
                ..page
            };
        }
    };
    let mut entries: Vec<FolderEntry> = entries
        .filter_map(|entry| {
            let entry = entry.ok()?;
            let name = entry.file_name().into_string().ok()?;
            // Follows links, so that a link to a folder can be opened.
            let about = std::fs::metadata(entry.path()).ok();
            let folder = about.as_ref().is_some_and(std::fs::Metadata::is_dir);
            let bytes = about.filter(|_| !folder).map_or(0, |about| about.len());
            Some(FolderEntry {
                name,
                folder,
                bytes,
            })
        })
        .collect();
    let sorted_by = |entry: &FolderEntry| (!entry.folder, entry.name.to_lowercase());
    entries.sort_by_cached_key(sorted_by);
    let total = u32::try_from(entries.len()).unwrap_or(u32::MAX);
    let mut room = PAGE_BYTES;
    let entries = entries.into_iter().skip(offset as usize).take(PAGE_ENTRIES);
    let entries = entries.take_while(|entry| {
        let json = serde_json::to_string(entry).map_or(PAGE_BYTES, |json| json.len() + 1);
        let fits = room.checked_sub(json);
        room = fits.unwrap_or(0);
        fits.is_some()
    });
    FolderPage {
        total,
        entries: entries.collect(),
        ..page
    }
}

#[cfg(test)]
#[path = "files_tests.rs"]
mod tests;
