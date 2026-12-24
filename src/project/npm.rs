use anyhow::{Context, Result};
use serde_json::value::RawValue;
use std::collections::HashMap;
use std::path::{Path, PathBuf};

use crate::version::AnnoVer;

use super::ProjectFile;

#[derive(Debug)]
pub struct NpmFile {
    path: PathBuf,
}

impl NpmFile {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl ProjectFile for NpmFile {
    fn path(&self) -> &Path {
        &self.path
    }

    fn current_version(&self) -> Result<Option<AnnoVer>> {
        let raw = std::fs::read_to_string(&self.path)?;
        let json: serde_json::Value = serde_json::from_str(&raw).context("invalid package.json")?;
        let ver = json["version"].as_str().and_then(AnnoVer::parse);
        Ok(ver)
    }

    fn update_version(&self, version: &AnnoVer) -> Result<()> {
        let raw = std::fs::read_to_string(&self.path)?;
        std::fs::write(&self.path, set_version(&raw, version)?)?;
        Ok(())
    }
}

/// Set the top-level `"version"`, leaving every other byte of `raw` as it was.
///
/// If there is none, one is inserted after `"name"`, or else as the first key.
fn set_version(raw: &str, version: &AnnoVer) -> Result<String> {
    // `RawValue`s borrow from `raw`, so they tell us where each value sits in it.
    let members: HashMap<String, &RawValue> =
        serde_json::from_str(raw).context("invalid package.json")?;
    let span = |key: &str| {
        members.get(key).map(|value| {
            let start = value.get().as_ptr() as usize - raw.as_ptr() as usize;
            start..start + value.get().len()
        })
    };

    let mut out = raw.to_string();
    if let Some(value) = span("version") {
        out.replace_range(value, &format!("\"{version}\""));
        return Ok(out);
    }

    // Copy the whitespace before the first key to match the file's indentation.
    let body = raw.find('{').context("invalid package.json")? + 1;
    let rest = &raw[body..];
    let indent = &rest[..rest.len() - rest.trim_start().len()];
    let entry = format!("\"version\": \"{version}\"");
    if let Some(name) = span("name") {
        out.insert_str(name.end, &format!(",{indent}{entry}"));
    } else if members.is_empty() {
        out.insert_str(body, &entry);
    } else {
        out.insert_str(body, &format!("{indent}{entry},"));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(raw: &str) -> String {
        set_version(raw, &AnnoVer::parse("2026.4").unwrap()).unwrap()
    }

    #[test]
    fn changes_only_the_top_level_version() {
        // Unsorted keys, nested "version" keys, 4-space indent, CRLF, escapes,
        // inline arrays and no trailing newline must all survive.
        let raw = "{\r\n    \"scripts\": { \"version\": \"echo \\\"}\\\" \\u00e9\", \"build\": \"tsc\" },\r\n    \"name\": \"app\",\r\n    \"version\" : \"2026.3\",\r\n    \"overrides\": {\r\n        \"zed\": { \"version\": \"2026.3\" },\r\n        \"abc\": \"1.0\"\r\n    },\r\n    \"files\": [\"b\", \"a\"]\r\n}";
        assert_eq!(
            set(raw),
            raw.replace("\"version\" : \"2026.3\"", "\"version\" : \"2026.4\"")
        );
    }

    #[test]
    fn replaces_non_string_version() {
        assert_eq!(set("{\"version\": null}\n"), "{\"version\": \"2026.4\"}\n");
    }

    #[test]
    fn inserts_missing_version() {
        assert_eq!(
            set("{\n\t\"private\": true,\n\t\"name\": \"app\",\n\t\"engines\": { \"version\": \"1\" }\n}\n"),
            "{\n\t\"private\": true,\n\t\"name\": \"app\",\n\t\"version\": \"2026.4\",\n\t\"engines\": { \"version\": \"1\" }\n}\n"
        );
        assert_eq!(
            set("{\n  \"private\": true\n}\n"),
            "{\n  \"version\": \"2026.4\",\n  \"private\": true\n}\n"
        );
        assert_eq!(set("{}\n"), "{\"version\": \"2026.4\"}\n");
    }

    #[test]
    fn rejects_invalid_json() {
        let version = AnnoVer::parse("2026.4").unwrap();
        assert!(set_version("{\"version\": ", &version).is_err());
        assert!(set_version("[]", &version).is_err());
    }
}
