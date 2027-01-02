use std::os::unix::fs::symlink;

use super::{disk::read_untrusted, shorten, visible};
use crate::{
    place::Kind,
    world::{Test, World, put},
};

#[test]
fn a_text_for_the_person_is_short_and_plain() {
    assert_eq!(shorten("  a mod \n", 20), "a mod");
    assert_eq!(shorten("abcdef", 6), "abcdef");
    assert_eq!(shorten("abcdefg", 6), "abcde…");
    // An escape sequence, a bell, and a character that turns the text around.
    assert_eq!(shorten("a\u{1b}[31mb\u{7}\u{202e}c\nd", 40), "a[31mbc\nd");
}

#[test]
fn a_file_that_never_ends_is_not_read() -> Test {
    let world = World::new()?;
    let root = world.add_mod("me__notes", "notes", "export default 1")?;
    std::fs::remove_file(root.join("README.md"))?;
    for name in [
        "README.md",
        "LICENSE",
        "keys.json",
        "themes/a.json",
        "layouts/a.json",
        "mods/notes/b.js",
    ] {
        put(&root, &format!("{name}.folder/x"), "")?;
        std::fs::remove_dir_all(root.join(format!("{name}.folder")))?;
        symlink("/dev/zero", root.join(name))?;
        assert_eq!(read_untrusted(&root.join(name)), None);
    }
    let plan = world.plan("me__notes", Kind::Layout, &["layouts/a.json"])?;
    assert!(plan.layouts.is_empty() && plan.themes.is_empty() && plan.keys.is_empty());
    assert_eq!(crate::content::content_hash(&plan)?.len(), 64);
    crate::scan::scan_plan(&plan);
    crate::licence::licence(&root, &root);
    Ok(())
}

#[test]
fn nothing_in_a_command_is_unseen() {
    let plain = "sh -c 'echo \"日本語 ✔️\"'\n\tend";
    assert_eq!(visible(plain), plain);
    assert_eq!(
        visible("a\rb\u{202e}c\u{200b}\u{1b}[8m"),
        "a\\u{d}b\\u{202e}c\\u{200b}\\u{1b}[8m"
    );
}
