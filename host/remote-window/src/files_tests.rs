//! Folders as the client browses them, and files in parts.

use std::path::PathBuf;

use super::*;

type Outcome = Result<(), Box<dyn std::error::Error>>;

struct Folder(PathBuf);

impl Folder {
    fn new(name: &str) -> std::io::Result<Self> {
        let id = std::process::id();
        let path = std::env::temp_dir().join(format!("yebisu-pick-{name}-{id}"));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)?;
        Ok(Self(path))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn folders_come_first_then_names() -> Outcome {
    let folder = Folder::new("order")?;
    std::fs::write(folder.0.join("b.txt"), "12345")?;
    std::fs::write(folder.0.join("A.txt"), "")?;
    std::fs::create_dir(folder.0.join("src"))?;
    std::os::unix::fs::symlink("src", folder.0.join("link"))?;
    std::os::unix::fs::symlink("nowhere", folder.0.join("broken"))?;
    let page = page(&folder.0, 0);
    let names: Vec<_> = page
        .entries
        .iter()
        .map(|entry| (entry.name.as_str(), entry.folder, entry.bytes))
        .collect();
    let expected = [
        ("link", true, 0),
        ("src", true, 0),
        ("A.txt", false, 0),
        ("b.txt", false, 5),
        ("broken", false, 0),
    ];
    assert_eq!(names, expected);
    assert_eq!((page.total, page.error.as_str()), (5, ""));
    let parent = std::env::temp_dir()
        .to_string_lossy()
        .trim_end_matches('/')
        .to_owned();
    assert_eq!(page.parent, Some(parent));
    Ok(())
}

#[test]
fn a_large_folder_comes_in_pages_that_fit() -> Outcome {
    let folder = Folder::new("large")?;
    // Names whose JSON is six times as long.
    for at in 0..300 {
        std::fs::write(folder.0.join(format!("{at:03}{}", "\u{1}".repeat(80))), "")?;
    }
    let mut names = Vec::new();
    let mut offset = 0;
    while offset < 300 {
        let page = page(&folder.0, offset);
        assert!(!page.entries.is_empty() && page.total == 300);
        let message = HostControl::Folder {
            id: 1,
            page: page.clone(),
        };
        message.to_bytes(1)?;
        offset += u32::try_from(page.entries.len())?;
        names.extend(page.entries.into_iter().map(|entry| entry.name));
    }
    assert_eq!(names.len(), 300);
    assert!(names.is_sorted());
    assert!(page(&folder.0, 1000).entries.is_empty());
    Ok(())
}

#[test]
fn a_folder_that_cannot_be_read_says_why() {
    assert!(!page(Path::new("/no such folder"), 0).error.is_empty());
    assert!(!page(Path::new("relative"), 0).error.is_empty());
}

#[test]
fn a_file_comes_in_parts_that_fit() -> Outcome {
    let folder = Folder::new("parts")?;
    let path = folder.0.join("a.bin");
    let bytes: Vec<u8> = (0..100_000_u32).map(|at| (at % 251) as u8).collect();
    std::fs::write(&path, &bytes)?;
    let path = path.to_string_lossy().into_owned();
    let mut read = Vec::new();
    loop {
        let part = content(1, &path, read.len() as u64);
        part.to_bytes(1)?;
        let HostControl::Content {
            total, data, error, ..
        } = part
        else {
            return Err("no content".into());
        };
        assert_eq!((total, error.as_str()), (100_000, ""));
        let data = STANDARD.decode(data)?;
        if data.is_empty() {
            break;
        }
        read.extend(data);
    }
    assert_eq!(read, bytes);
    for path in ["/no such file", "/", "/dev/zero", "relative"] {
        let part = content(1, path, 0);
        assert!(matches!(part, HostControl::Content { error, .. } if !error.is_empty()));
    }
    Ok(())
}
