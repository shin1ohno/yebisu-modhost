use super::*;
use crate::world::{Test, World, put};

const BAR: &str = r#"import { div } from "gpui-kit";
import { shared } from "herdr";
const panelWidths = 2 * 78;
const iconWidths = 3 * 32;
const enabled = shared("workspace.panels") ?? ["files", "changes"];
render()
  .when(enabled.includes("changes"), d => d.child(panelButton("changes", "Changes", ICON)))
  .end();
"#;

fn panel(id: &str, has_button: bool) -> Panel {
    Panel {
        id: id.to_owned(),
        label: "Notes".to_owned(),
        icon: "mods/notes/icon.svg".to_owned(),
        has_button,
    }
}

#[test]
fn the_bar_knows_the_panel_of_an_entry() {
    let code = bar(BAR, &[panel("notes", true), panel("more", false)]).unwrap_or_default();
    for part in [
        "import { shared } from \"herdr\";\n\n// Panels of gallery entries",
        "const PANELS = [{\"id\": \"notes\", \"label\": \"Notes\"",
        "const enabled = [...(shared(\"workspace.panels\") ?? [\"files\", \"changes\"]), ...PANELS.map(p => p.id)];",
        "const panelWidths = 2 * 78 + 78;",
        "const iconWidths = 3 * 32 + 32;",
        "  .children(panelIcons ? PANELS.filter(p => p.button)",
    ] {
        assert!(code.contains(part), "{part}\n{code}");
    }
    // A bar of another Herdr is left as it is.
    assert_eq!(bar("const enabled = other;", &[panel("notes", true)]), None);
}

#[test]
fn the_button_has_the_mods_own_drawing() -> Test {
    let world = World::new()?;
    let folder = world.path("notes");
    assert_eq!(
        icon(&folder, "notes", "notes-me", "x"),
        "mods/files/file.svg"
    );
    put(&folder, "only.svg", "")?;
    assert_eq!(
        icon(&folder, "notes", "notes-me", "x"),
        "mods/notes-me/only.svg"
    );
    put(&folder, "panel.svg", "")?;
    assert_eq!(icon(&folder, "notes", "notes", "x"), "mods/notes/panel.svg");
    put(&folder, "x.svg", "")?;
    assert_eq!(icon(&folder, "notes", "notes", "x"), "mods/notes/x.svg");
    Ok(())
}
