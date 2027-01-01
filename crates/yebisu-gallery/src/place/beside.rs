//! Pictures and themes that a layout names, wherever the repository has them.

use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

use serde_json::Value;

use super::{
    files::{below, is_followed, walk},
    json,
    text::{length, patterns},
};

patterns! {
    PICTURE = r#""((?:layouts|backgrounds)/[\w. /-]+\.(?:svg|png|jpe?g|gif|webp))""#;
    THEME_NAME = r"\A(?:[\w.-]+)\z";
}

fn is_plain_file(path: &Path) -> bool {
    path.is_file() && !path.is_symlink()
}

/// The pictures a layout in `folder` names beside itself, such as its preview in
/// the list of layouts, by their path in the app home.
pub fn pictures(layout: &Value, folder: &Path, base: &Path) -> BTreeMap<String, PathBuf> {
    let text = json::line(layout);
    let named: BTreeSet<&str> = PICTURE.all(&text).iter().map(|one| one.text(1)).collect();
    let find = |path: &str| {
        let (_, inside) = path.split_once('/')?;
        let name = path.rsplit('/').next()?;
        let places = [
            folder.join(inside),
            base.join(path),
            folder.parent().unwrap_or(folder).join(path),
            base.join(name),
        ];
        let is_safe = !path.split('/').any(|part| part == "..");
        places
            .into_iter()
            .find(|place| is_plain_file(place))
            .filter(|_| is_safe)
    };
    named
        .into_iter()
        .filter_map(|path| Some((path.to_owned(), find(path)?)))
        .collect()
}

pub fn theme_names(layout: &Value) -> Vec<String> {
    let names = match layout.get("theme") {
        Some(Value::String(name)) => vec![name.as_str()],
        Some(Value::Object(pair)) => pair.values().filter_map(Value::as_str).collect(),
        _ => Vec::new(),
    };
    names.into_iter().map(str::to_owned).collect()
}

/// A theme file of the repository that lies outside the entry's own folder
/// `themes`, the closest one.
pub fn find_theme(name: &str, root: &Path, base: &Path) -> Option<PathBuf> {
    if !THEME_NAME.is_in(name) {
        return None;
    }
    let file = format!("{name}.json");
    let base = below(base, root);
    let is_theme = |path: &PathBuf| {
        let Some(theme) = json::load_dict(path) else {
            return false;
        };
        let fields = ["background", "foreground", "ansi"];
        is_plain_file(path) && fields.iter().all(|field| theme.contains_key(*field))
    };
    let folders = walk(root, &is_followed).into_iter();
    let hits = folders
        .filter(|folder| folder.files.contains(&file))
        .map(|folder| folder.path.join(&file))
        .filter(is_theme);
    hits.min_by_key(|path| {
        let path = below(path, root);
        let shared = path.split('/').zip(base.split('/'));
        let shared: usize = shared
            .take_while(|(one, other)| one == other)
            .map(|(part, _)| length(part) + 1)
            .sum();
        (std::cmp::Reverse(shared), length(&path), path)
    })
}

/// A layout that names a theme nobody has is refused as a whole. Without the name
/// it shows in the theme the person has set.
pub fn without_themes(layout: &mut Value, gone: &BTreeSet<String>) {
    let is_gone = |theme: &Value| theme.as_str().is_some_and(|name| gone.contains(name));
    let is_lost = match layout.get_mut("theme") {
        Some(Value::Object(pair)) => {
            let left = pair.values().find(|theme| !is_gone(theme)).cloned();
            if let Some(left) = &left {
                for (when, theme) in pair.iter_mut().filter(|(_, theme)| is_gone(theme)) {
                    *theme = match when.as_str() {
                        "light" => "paper".into(),
                        "dark" => "graphite".into(),
                        _ => left.clone(),
                    };
                }
            }
            left.is_none()
        }
        Some(theme) => is_gone(theme),
        None => false,
    };
    if is_lost && let Some(layout) = layout.as_object_mut() {
        layout.shift_remove("theme");
    }
}
