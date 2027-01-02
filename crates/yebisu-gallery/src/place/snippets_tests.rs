use super::*;
use crate::world::{Test, World, put};

const SHIPPED: &str = "import { run, tabs } from \"herdr\";\nimport { div } from \"gpui-kit\";\n\nexport default class Tabs {\n  render() {\n    return div()\n      .child(panelButton(\"files\", \"Files\"))\n      .child(panelButton(\"changes\", \"Changes\"));\n  }\n}\n";

fn found(docs: &str) -> Test<(Vec<Changed>, LeftOut)> {
    let world = World::new()?;
    let shipped = world.path("shipped/tabs");
    // The last line of a chain ends with the statement, which no child can follow.
    put(
        &shipped,
        "main.js",
        SHIPPED.replace("\"Changes\"));", "\"Changes\"))\n      .end();"),
    )?;
    let names = |all: &[&str]| all.iter().map(|name| (*name).to_owned()).collect();
    let exports = Exports::from([
        ("herdr".to_owned(), names(&["run", "tabs", "exec"])),
        ("gpui-kit".to_owned(), names(&["div", "svg"])),
    ]);
    let ask = Ask {
        base: &world.path("entry"),
        docs,
        shipped: &[("tabs".to_owned(), shipped)].into(),
        have: &BTreeSet::new(),
        lead: None,
    };
    Ok(find(&ask, &exports))
}

const CLONE: &str = "Run `mod.clone {\"name\": \"tabs\", \"as\": \"my-tabs\"}`.\n\n";

#[test]
fn code_goes_where_the_words_say() -> Test {
    let docs = format!(
        "{CLONE}In `mods/my-tabs/main.js` add this after the Changes button:\n\n```js\n.child(svg(\"x\").onClick(() => exec(\"true\")))\n.child(div())\n.child(div())\n.child(div())\n.child(div())\n.child(div())\n.child(div())\n```\n"
    );
    let (got, lost) = found(&docs)?;
    let [one] = got.as_slice() else {
        return Err(format!("{got:?} {lost:?}").into());
    };
    assert_eq!((one.name.as_str(), one.of.as_str()), ("my-tabs", "tabs"));
    let text = one.files.get("main.js").ok_or("no text")?;
    assert!(
        text.contains("\"Changes\"))\n      .child(svg(\"x\")"),
        "{text}"
    );
    // What it uses is imported.
    assert!(
        text.contains("import { run, tabs, exec } from \"herdr\";"),
        "{text}"
    );
    assert!(
        text.contains("import { div, svg } from \"gpui-kit\";"),
        "{text}"
    );
    Ok(())
}

#[test]
fn what_has_no_one_place_is_left_to_the_person() -> Test {
    for code in [
        "add a button:\n\n```js\n.child(div())\n```\n",
        "add this after the Changes button:\n\n```js\n.child(unknownName())\n```\n",
    ] {
        let (got, lost) = found(&format!("{CLONE}In `mods/my-tabs/main.js` {code}"))?;
        assert!(got.is_empty(), "{got:?}");
        assert!(lost[0].1.contains("by hand"), "{lost:?}");
    }
    Ok(())
}
