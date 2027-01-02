//! Under what licence an entry is, as its files say.

use std::path::Path;

use crate::place::{
    files::names,
    text::{self, patterns},
};

patterns! {
    HEADING = r"(?im)^#+\s*licen[cs]e\b[^\n]*\n+([^\n#][^\n]{0,200})";
    NAME = r"(?i)\b(MIT|Apache(?:[ -]License)?(?:,? Version)?[ -]?2(?:\.0)?|AGPL-?v?3(?:\.0)?|LGPL-?v?[23](?:\.[01])?|GPL-?v?[23](?:\.0)?|MPL-?2\.0|BSD-?[23](?:-Clause)?|ISC|Unlicense|CC0(?:-1\.0)?|0BSD|WTFPL|CC[- ]BY(?:-[A-Z]{2})*(?:-?4\.0)?|public domain|all rights reserved)\b";
}

/// Words of the usual licences, the more special ones first.
const TEXTS: [(&str, &str); 15] = [
    ("GNU AFFERO GENERAL PUBLIC LICENSE", "AGPL-3.0"),
    ("GNU LESSER GENERAL PUBLIC LICENSE", "LGPL"),
    ("GNU GENERAL PUBLIC LICENSE Version 2", "GPL-2.0"),
    ("GNU GENERAL PUBLIC LICENSE", "GPL-3.0"),
    ("Apache License Version 2.0", "Apache-2.0"),
    ("Mozilla Public License Version 2.0", "MPL-2.0"),
    ("Mozilla Public License, version 2.0", "MPL-2.0"),
    ("This is free and unencumbered software", "Unlicense"),
    ("CC0 1.0 Universal", "CC0-1.0"),
    ("DO WHAT THE FUCK YOU WANT TO", "WTFPL"),
    ("Neither the name of", "BSD-3-Clause"),
    (
        "Redistribution and use in source and binary forms",
        "BSD-2-Clause",
    ),
    ("copies or substantial portions of the Software", "MIT"),
    ("with or without fee is hereby granted", "ISC"),
    ("All rights reserved", "all rights reserved"),
];

/// The licence of the entry in `base`, or of its repository.
pub fn licence(root: &Path, base: &Path) -> String {
    for folder in [base, root] {
        let files = names(folder);
        let file = files.iter().find(|name| {
            let name = name.to_lowercase();
            ["license", "licence", "copying", "unlicense"]
                .iter()
                .any(|start| name.starts_with(start))
        });
        if let Some(file) = file
            && let Some(text) = text::read(&folder.join(file))
        {
            let line: Vec<&str> = text.split_whitespace().collect();
            let line = line.join(" ").to_lowercase();
            let known = TEXTS
                .iter()
                .find(|(words, _)| line.contains(&words.to_lowercase()));
            return known.map_or_else(
                || format!("its own, see {file}"),
                |(_, name)| (*name).to_owned(),
            );
        }
    }
    for folder in [base, root] {
        for file in ["README.md", "RECIPE.md"] {
            let text = text::read(&folder.join(file)).unwrap_or_default();
            let said = HEADING.groups(&text);
            let named = said.and_then(|said| Some(NAME.groups(said.text(1))?.text(1).to_owned()));
            if let Some(named) = named {
                return format!("{named}, says its {file}");
            }
        }
    }
    "none stated, so all rights are its author's".to_owned()
}

#[cfg(test)]
#[path = "licence_tests.rs"]
mod tests;
