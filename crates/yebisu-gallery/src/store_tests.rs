use std::{collections::BTreeSet, fs, time::Duration};

use super::*;
use crate::world::{Test, World, commit, files, put};

fn store(world: &World) -> Store {
    let address = world.path("repositories");
    Store::new(world.path("store"), &address.to_string_lossy())
}

#[test]
fn a_commit_is_fetched_once_and_without_its_history() -> Test {
    let world = World::new()?;
    let root = world.path("repositories/me/notes");
    put(&root, "a.txt", "old")?;
    commit(&root)?;
    put(&root, "a.txt", "new")?;
    // A hook and a filter of the repository's own must not run.
    put(&root, ".gitattributes", "* filter=evil\n")?;
    let head = commit(&root)?;

    let store = store(&world);
    assert_eq!(store.get(&head), None);
    let folder = store.fetch("me/notes", &head)?;
    let names: Vec<_> = files(&folder)?.into_iter().map(|(name, _)| name).collect();
    assert_eq!(names, [".gitattributes", "a.txt"]);
    assert_eq!(fs::read_to_string(folder.join("a.txt"))?, "new");

    fs::remove_dir_all(&root)?;
    assert_eq!(store.fetch("me/notes", &head)?, folder);
    Ok(())
}

#[test]
fn a_fetch_that_fails_leaves_nothing() -> Test {
    let world = World::new()?;
    let root = world.path("repositories/me/notes");
    put(&root, "a.txt", "x")?;
    commit(&root)?;
    let store = store(&world);
    let nobody = "0".repeat(40);
    assert!(matches!(
        store.fetch("me/notes", &nobody),
        Err(Error::Program { name: "git", .. })
    ));
    assert!(store.fetch("me/../notes", &nobody).is_err());
    assert!(store.fetch("me/notes", "HEAD").is_err());
    assert!(store.fetch("me/notes", "--upload-pack=x").is_err());
    assert_eq!(fs::read_dir(world.path("store"))?.count(), 0);
    Ok(())
}

#[test]
fn old_commits_make_room_unless_they_are_kept() -> Test {
    let world = World::new()?;
    let store = store(&world);
    let commits: Vec<String> = ["a", "b", "c"].iter().map(|name| name.repeat(40)).collect();
    for (age, commit) in commits.iter().rev().enumerate() {
        let folder = world.path("store").join(commit);
        put(&folder, "x", vec![0; 10_000])?;
        let time = SystemTime::now() - Duration::from_secs(60 * age as u64);
        fs::File::open(&folder)?.set_modified(time)?;
    }
    for (name, age) in [("old", 3600), ("young", 1)] {
        let folder = world.path("store").join(format!("incoming-{name}"));
        put(&folder, "a", "cut short")?;
        let time = SystemTime::now() - Duration::from_secs(age);
        fs::File::open(&folder)?.set_modified(time)?;
    }
    // `a` is the oldest, but kept.
    let kept = BTreeSet::from([commits.first().cloned().unwrap_or_default()]);
    store.prune_to(&kept, 20_000)?;
    let left = crate::place::files::names(&world.path("store"));
    let expected = [
        commits[0].clone(),
        commits[2].clone(),
        "incoming-young".to_owned(),
    ];
    assert_eq!(left, expected);
    Ok(())
}

/// A few kilobytes of Git can name more files than a disk has room for.
#[test]
fn many_empty_files_are_too_large() -> Test {
    let world = World::new()?;
    let root = world.path("repositories/evil/bomb");
    for file in 0..400 {
        put(&root, &format!("a/{file}"), "")?;
    }
    commit(&root)?;
    let git = |args: &[&str], given: &str| -> Test<String> {
        let mut child = std::process::Command::new("git")
            .args(args)
            .current_dir(&root)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            std::io::Write::write_all(&mut stdin, given.as_bytes())?;
        }
        Ok(String::from_utf8(child.wait_with_output()?.stdout)?
            .trim()
            .to_owned())
    };
    // The same folder 400 times.
    let tree = git(&["rev-parse", "HEAD:a"], "")?;
    let all: String = (0..400)
        .map(|at| format!("040000 tree {tree}\td{at}\n"))
        .collect();
    let tree = git(&["mktree"], &all)?;
    let name = ["-c", "user.name=t", "-c", "user.email=t@localhost"];
    let head = git(
        &[&name[..], &["commit-tree", &tree, "-m", "x"]].concat(),
        "",
    )?;
    git(&["update-ref", "HEAD", &head], "")?;
    let mut store = store(&world);
    store.most.names = 5_000;
    let fetched = store.fetch("evil/bomb", &head);
    assert!(matches!(fetched, Err(Error::TooLarge(_))), "{fetched:?}");
    assert_eq!(fs::read_dir(world.path("store"))?.count(), 0);

    // `prune` sees what such files take.
    let few = Weight::of(&root.join("a"), MOST);
    assert_eq!((few.names, few.bytes), (400, 400 * NAME_BYTES));
    Ok(())
}
