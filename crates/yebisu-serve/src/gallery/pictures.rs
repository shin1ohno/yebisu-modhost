//! The gallery's own picture of an entry, kept on the host so that the client can
//! `fetch` it.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use yebisu_gallery::index::{Curl, Fetch, Listed, OFFICIAL};

/// The file, if the gallery has a picture and it could be fetched.
pub fn picture(entry: &Listed, folder: &Path) -> Option<PathBuf> {
    let url = entry.picture.as_deref()?;
    // Only from the gallery itself: the address is from the index.
    let path = url.strip_prefix(OFFICIAL)?;
    let end = path.rsplit_once('.').map(|(_, end)| end)?;
    if !["png", "jpg", "jpeg", "webp", "gif"].contains(&end) || !path.starts_with('/') {
        return None;
    }
    let name: String = Sha256::digest(url)
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let file = folder.join(format!("{name}.{end}"));
    if !file.is_file() {
        std::fs::create_dir_all(folder).ok()?;
        let fresh = folder.join(format!("{name}.{end}.new"));
        let got = Curl.get(url, None, &fresh).ok().flatten();
        let kept = got.and_then(|_| std::fs::rename(&fresh, &file).ok());
        let _ = std::fs::remove_file(&fresh);
        kept?;
    }
    Some(file)
}
