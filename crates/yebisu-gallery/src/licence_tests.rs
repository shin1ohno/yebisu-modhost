use std::{error::Error, fs};

use super::licence;

#[test]
fn a_licence_is_known_by_its_words() -> Result<(), Box<dyn Error>> {
    let root = tempfile::tempdir()?;
    let base = root.path().join("notes");
    fs::create_dir(&base)?;
    let of = || licence(root.path(), &base);
    assert_eq!(of(), "none stated, so all rights are its author's");

    fs::write(
        root.path().join("README.md"),
        "# Notes\n\n## License\n\nMIT, see above\n",
    )?;
    assert_eq!(of(), "MIT, says its README.md");

    let words = "The above copyright notice shall be included in all\ncopies or substantial\nportions of the Software.";
    fs::write(root.path().join("LICENSE"), words)?;
    assert_eq!(of(), "MIT");

    // The entry's own one counts before its repository's.
    fs::write(
        base.join("COPYING"),
        "GNU AFFERO GENERAL PUBLIC LICENSE\n  Version 3",
    )?;
    assert_eq!(of(), "AGPL-3.0");
    fs::write(base.join("COPYING"), "Do as you like.")?;
    assert_eq!(of(), "its own, see COPYING");
    Ok(())
}
