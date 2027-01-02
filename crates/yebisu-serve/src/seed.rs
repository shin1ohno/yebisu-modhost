//! Herdr's app home for the iPad, before its first start: no welcome, no
//! updates, no telemetry. Files that are there already are the person's.

use std::path::Path;

use serde_json::{Value, json};

use crate::Result;

/// `version` is herdr-app's own; without it "What's new" would open.
pub fn seed(home: &Path, version: &str) -> Result<()> {
    let files: [(&str, Value); 3] = [
        (
            "settings.json",
            json!({"zoom": 1.0, "telemetry": false, "updates": "off"}),
        ),
        (
            "shared.json",
            json!({"frame.welcomed": "skipped", "workspace.panels": ["files", "changes"]}),
        ),
        (
            "update-notes.json",
            json!({"last_run": version, "presented": []}),
        ),
    ];
    for (name, value) in files {
        let path = home.join(name);
        if !path.try_exists()? {
            yebisu_gallery::write_json(&path, &value)?;
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "seed_tests.rs"]
mod tests;
