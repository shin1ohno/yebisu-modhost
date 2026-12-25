//! Giving a mod another name where its own is taken. This is what Herdr's
//! `mod.clone` rewrites, and commands and the names in `mod.open` too. Names
//! that a script makes at run time escape it.

use serde_json::Value;

use crate::place::text::{Pattern, literal};

pub fn rename_text(text: &str, from: &str, to: &str) -> String {
    let mut text = text.replace(&format!("mods/{from}/"), &format!("mods/{to}/"));
    for quote in ['"', '\'', '`'] {
        text = text.replace(
            &format!("{quote}mods/{from}{quote}"),
            &format!("{quote}mods/{to}{quote}"),
        );
        let command = Pattern::new(format!(
            r"{}\.(?=[a-z][\w-]*{quote})",
            literal(&format!("{quote}{from}"))
        ));
        text = command.replace(&text, |_| format!("{quote}{to}."));
        text = text.replace(
            &format!("{quote}mod.open:{from}{quote}"),
            &format!("{quote}mod.open:{to}{quote}"),
        );
        for key in ["mod", "\"mod\"", "'mod'"] {
            for space in ["", " "] {
                text = text.replace(
                    &format!("{key}:{space}{quote}{from}{quote}"),
                    &format!("{key}:{space}{quote}{to}{quote}"),
                );
            }
        }
        let call = Pattern::new(format!(
            r#"(mod\.open["'`]\s*,\s*\{{\s*["']?name["']?\s*:\s*){}"#,
            literal(&format!("{quote}{from}{quote}"))
        ));
        text = call.replace(&text, |groups| {
            format!("{}{quote}{to}{quote}", groups.text(1))
        });
    }
    text
}

/// A layout, or props, with the mods' new names.
pub fn rename_mods(value: &Value, new_name: &dyn Fn(&str) -> String) -> Value {
    let named = |value: &Value| match value {
        Value::String(name) => new_name(name).into(),
        other => other.clone(),
    };
    match value {
        Value::Object(dict) => dict
            .iter()
            .map(|(key, value)| {
                let value = match (key.as_str(), value) {
                    ("mod" | "toast" | "terminal_menu", Value::String(_)) => named(value),
                    ("link_handlers", Value::Array(names)) => names.iter().map(named).collect(),
                    _ => rename_mods(value, new_name),
                };
                (key.clone(), value)
            })
            .collect(),
        Value::Array(values) => values
            .iter()
            .map(|value| rename_mods(value, new_name))
            .collect(),
        plain => plain.clone(),
    }
}

#[cfg(test)]
#[path = "rename_tests.rs"]
mod tests;
