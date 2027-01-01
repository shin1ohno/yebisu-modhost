use std::{fs, os::unix::fs::PermissionsExt};

use crate::{
    remove,
    world::{Test, World, put},
};

/// Go keeps what it downloaded in such folders. As root this says nothing.
#[test]
fn folders_that_nobody_may_change_are_removed_too() -> Test {
    let world = World::new()?;
    let root = world.path("home");
    put(&root, "go/pkg/mod/one/go.mod", "module one")?;
    put(&world.path(""), "mine/file", "stays")?;
    std::os::unix::fs::symlink(world.path("mine"), root.join("go/pkg/mod/link"))?;
    let closed = fs::Permissions::from_mode(0o555);
    for name in ["go/pkg/mod/one", "go/pkg/mod"] {
        fs::set_permissions(root.join(name), closed.clone())?;
    }
    fs::set_permissions(world.path("mine"), closed.clone())?;
    remove(&root)?;
    assert!(!root.exists());
    // A link is removed and what it leads to is left alone.
    let mode = fs::metadata(world.path("mine"))?.permissions().mode();
    assert_eq!(mode & 0o777, 0o555);
    fs::set_permissions(world.path("mine"), fs::Permissions::from_mode(0o755))?;
    Ok(())
}
