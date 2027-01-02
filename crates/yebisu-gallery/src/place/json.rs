//! JSON of the entries, read without trust: anything can stand anywhere.

use std::path::Path;

use serde_json::{Map, Value};

pub type Dict = Map<String, Value>;

/// The value in a file, or nothing if there is none that can be read.
pub fn load(path: &Path) -> Option<Value> {
    let bytes = crate::disk::read_untrusted(path)?;
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
    serde_json::from_slice(bytes).ok()
}

pub fn load_dict(path: &Path) -> Option<Dict> {
    match load(path)? {
        Value::Object(dict) => Some(dict),
        _ => None,
    }
}

pub fn text<'v>(value: &'v Value, key: &str) -> Option<&'v str> {
    value.get(key)?.as_str()
}

/// A number within bounds; what is none has the default.
pub fn number(value: Option<&Value>, low: f64, high: f64) -> Option<f64> {
    let number = value?.as_f64()?;
    Some(number.max(low).min(high))
}

/// Whether Python would call it true.
pub fn is_true(value: Option<&Value>) -> bool {
    match value {
        None | Some(Value::Null) => false,
        Some(Value::Bool(value)) => *value,
        Some(Value::Number(number)) => number.as_f64() != Some(0.0),
        Some(Value::String(text)) => !text.is_empty(),
        Some(Value::Array(list)) => !list.is_empty(),
        Some(Value::Object(dict)) => !dict.is_empty(),
    }
}

/// Children, handlers and the like: nothing if it is no list.
pub fn list<'v>(value: &'v Value, key: &str) -> &'v [Value] {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

/// A list of a mod.json; anything else counts as an empty one.
pub fn list_of<'v>(dict: &'v Dict, key: &str) -> &'v [Value] {
    let list = dict.get(key).and_then(Value::as_array);
    list.map(Vec::as_slice).unwrap_or_default()
}

/// On one line and in ASCII, the form in which the rules search JSON for words.
pub fn line(value: &Value) -> String {
    let mut out = String::new();
    write(value, &mut out);
    out
}

pub fn dict_line(dict: &Dict) -> String {
    let mut out = String::new();
    write_dict(dict, &mut out);
    out
}

fn write(value: &Value, out: &mut String) {
    match value {
        Value::String(text) => write_text(text, out),
        Value::Array(list) => {
            out.push('[');
            for (at, value) in list.iter().enumerate() {
                if at > 0 {
                    out.push_str(", ");
                }
                write(value, out);
            }
            out.push(']');
        }
        Value::Object(dict) => write_dict(dict, out),
        plain => out.push_str(&plain.to_string()),
    }
}

fn write_dict(dict: &Dict, out: &mut String) {
    out.push('{');
    for (at, (key, value)) in dict.iter().enumerate() {
        if at > 0 {
            out.push_str(", ");
        }
        write_text(key, out);
        out.push_str(": ");
        write(value, out);
    }
    out.push('}');
}

fn write_text(text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{8}' => out.push_str("\\b"),
            '\u{c}' => out.push_str("\\f"),
            ' '..='~' => out.push(c),
            _ => {
                for unit in c.encode_utf16(&mut [0; 2]) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
        }
    }
    out.push('"');
}

/// The value that starts at `start`, and where it ends.
pub fn read_at(text: &str, start: usize) -> Option<(Value, usize)> {
    let mut values = serde_json::Deserializer::from_str(text.get(start..)?).into_iter();
    let value = values.next()?.ok()?;
    Some((value, start + values.byte_offset()))
}

#[cfg(test)]
#[path = "json_tests.rs"]
mod tests;
