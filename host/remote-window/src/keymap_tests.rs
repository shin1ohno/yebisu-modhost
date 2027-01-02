//! The rule against GPUI's own keymap.

use gpui::{KeyBinding, KeyBindingContextPredicate, Keymap, NoAction, OperatingSystem, actions};

use super::*;

actions!(keymap_tests, [Act, Send]);

fn keymap(bindings: &[(&str, bool, Option<&str>)]) -> Keymap {
    let bindings = bindings.iter().filter_map(|(keys, is_on, context)| {
        let action: Box<dyn gpui::Action> = if *is_on {
            Box::new(Act)
        } else {
            Box::new(NoAction)
        };
        let context =
            context.map(|context| KeyBindingContextPredicate::parse(context).map(Into::into));
        let context = context.transpose().ok()?;
        let os = OperatingSystem::Linux;
        KeyBinding::load_with_dummy_mapper(keys, action, context, false, None, os).ok()
    });
    Keymap::new(bindings.collect())
}

/// What `pressed` means where these contexts are around the keyboard.
fn meaning(keymap: &Keymap, pressed: &str, focus: &[&str]) -> Option<String> {
    let keystroke = Keystroke::parse_with_os(pressed, OperatingSystem::Linux).ok()?;
    let focus: Vec<KeyContext> = focus
        .iter()
        .filter_map(|context| KeyContext::parse(context).ok())
        .collect();
    let bound = |keystroke: &Keystroke, focus: &[KeyContext]| {
        let (bindings, pending) = keymap.bindings_for_input(std::slice::from_ref(keystroke), focus);
        bindings.len() + usize::from(pending)
    };
    let meant = meant(&keystroke, &focus, &bound)?;
    Some(meant.unparse(OperatingSystem::Linux))
}

#[test]
fn command_finds_what_is_bound_to_control() {
    let keymap = keymap(&[
        ("secondary-enter", true, Some("Input")),
        ("secondary-k s", true, None),
        ("ctrl-shift-t", true, None),
    ]);
    let input = ["Window", "Input"];
    let control = |keys: &str| Some(keys.to_owned());
    assert_eq!(meaning(&keymap, "cmd-enter", &input), control("ctrl-enter"));
    assert_eq!(meaning(&keymap, "cmd-enter", &["Window"]), None);
    // The first of two keys.
    assert_eq!(meaning(&keymap, "cmd-k", &input), control("ctrl-k"));
    let shifted = meaning(&keymap, "cmd-shift-t", &["Window"]);
    assert_eq!(shifted, control("ctrl-shift-t"));
    // Nothing is bound to it, and other keys mean what they say.
    for keys in ["cmd-j", "enter", "ctrl-enter", "ctrl-cmd-enter", "alt-k"] {
        assert_eq!(meaning(&keymap, keys, &input), None, "{keys}");
    }
}

#[test]
fn what_is_bound_to_command_stays() {
    let keymap = keymap(&[
        ("ctrl-s", true, None),
        ("cmd-s", true, Some("Editor")),
        ("cmd-g g", true, None),
        ("ctrl-g", true, None),
    ]);
    assert_eq!(meaning(&keymap, "cmd-s", &["Window", "Editor"]), None);
    assert!(meaning(&keymap, "cmd-s", &["Window"]).is_some());
    assert_eq!(meaning(&keymap, "cmd-g", &["Window"]), None);
}

#[test]
fn nothing_is_typed_into_a_terminal() {
    let keymap = keymap(&[
        ("ctrl-left", true, Some("Terminal")),
        ("ctrl-1", true, None),
        ("ctrl-k", true, None),
        ("ctrl-k", false, Some("Terminal")),
        ("ctrl-f", true, None),
        ("ctrl-f", true, Some("Terminal")),
    ]);
    let terminal = ["Window", "Pane", "Terminal"];
    // The app's shortcuts are there, those of the terminal and a letter for the
    // program are not.
    assert!(meaning(&keymap, "cmd-1", &terminal).is_some());
    for keys in ["cmd-left", "cmd-c", "cmd-k", "cmd-f"] {
        assert_eq!(meaning(&keymap, keys, &terminal), None, "{keys}");
    }
    assert!(meaning(&keymap, "cmd-k", &["Window", "Pane"]).is_some());
}
