use std::{error::Error, fs};

use super::*;

#[test]
fn only_pictures_are_read() -> Result<(), Box<dyn Error>> {
    let folder = tempfile::tempdir()?;
    let pictures = folder.path().join("pictures");
    fs::create_dir(&pictures)?;
    fs::write(pictures.join("a.png"), vec![7; 50_000])?;
    fs::write(folder.path().join("secret"), "x")?;
    std::os::unix::fs::symlink(folder.path().join("secret"), pictures.join("link"))?;
    let read = |name: &str, offset| {
        let path = pictures.join(name);
        match content(1, &path.to_string_lossy(), offset, &pictures) {
            HostControl::Content {
                total, data, error, ..
            } => (total, data.len(), error.is_empty()),
            _ => (0, 0, false),
        }
    };
    assert_eq!(read("a.png", 0), (50_000, 60_000, true));
    assert_eq!(read("a.png", 45_000), (50_000, 6668, true));
    for name in ["../secret", "link", "nobody", ""] {
        assert_eq!(read(name, 0), (0, 0, false), "{name}");
    }
    Ok(())
}
