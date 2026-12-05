//! The wrangler config of a project: `wrangler.jsonc`, `wrangler.json`, or
//! `wrangler.toml`.

use std::path::Path;

use serde_json::Value;
use urepo_api::ExtensionError;
use urepo_sys::{Error, Sys};

/// The names of a wrangler config, in the order that wrangler reads them.
const FILES: [&str; 3] = ["wrangler.jsonc", "wrangler.json", "wrangler.toml"];

/// What the extension reads of a wrangler config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WranglerConfig {
    /// `assets.directory`, from the folder of the project, without a leading
    /// `./`.
    pub(crate) assets: String,
}

impl WranglerConfig {
    /// The config in `folder`, the folder of the project at `path`.
    ///
    /// # Errors
    ///
    /// When the project has no config, when it cannot be read, when it has
    /// no `assets.directory`, and when it has a `main` script or a
    /// `build.command`, which `wrangler deploy` would build again.
    pub(crate) fn read(sys: &dyn Sys, folder: &Path, path: &str) -> Result<Self, ExtensionError> {
        for name in FILES {
            let bytes = match sys.read(&folder.join(name)) {
                Ok(bytes) => bytes,
                Err(Error::NotFound { .. }) => continue,
                Err(error) => return Err(ExtensionError::new(error.to_string())),
            };
            let shown = format!("{path}/{name}");
            let text = String::from_utf8_lossy(&bytes);
            let value = if name.ends_with(".toml") {
                toml_edit::de::from_str::<Value>(&text).map_err(|error| error.to_string())
            } else {
                serde_json::from_str::<Value>(&without_comments(&text))
                    .map_err(|error| error.to_string())
            }
            .map_err(|reason| ExtensionError::new(format!("{shown} cannot be read: {reason}")))?;
            return Self::from_value(&value, &shown);
        }
        Err(ExtensionError::new(format!(
            "{path} has no wrangler config\n  fix: add {path}/wrangler.jsonc with assets.directory"
        )))
    }

    fn from_value(value: &Value, shown: &str) -> Result<Self, ExtensionError> {
        if value.get("main").is_some() {
            return Err(ExtensionError::new(format!(
                "{shown} names a main script, and a deploy of a Worker script is not built yet in this urepo"
            )));
        }
        if value.pointer("/build/command").is_some() {
            return Err(ExtensionError::new(format!(
                "{shown} has build.command, so wrangler deploy would build again\n  fix: remove build.command, and let the build task make the files"
            )));
        }
        let Some(directory) = value.pointer("/assets/directory").and_then(Value::as_str) else {
            return Err(ExtensionError::new(format!(
                "{shown} has no assets.directory\n  fix: add \"assets\": {{ \"directory\": \"./dist\" }}"
            )));
        };
        let assets = directory.trim_start_matches("./").trim_end_matches('/');
        if assets.is_empty() || assets.starts_with("..") || assets.starts_with('/') {
            return Err(ExtensionError::new(format!(
                "{shown} has assets.directory {directory}, outside the folder of the project"
            )));
        }
        Ok(Self {
            assets: assets.to_owned(),
        })
    }
}

/// `text` without its `//` and `/* */` comments, and without a comma before a
/// closing bracket, as JSON with comments allows.
fn without_comments(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut characters = text.chars().peekable();
    let mut in_string = false;
    while let Some(character) = characters.next() {
        if in_string {
            plain.push(character);
            if character == '\\' {
                if let Some(escaped) = characters.next() {
                    plain.push(escaped);
                }
            } else if character == '"' {
                in_string = false;
            }
            continue;
        }
        match (character, characters.peek()) {
            ('"', _) => {
                in_string = true;
                plain.push(character);
            }
            ('/', Some('/')) => {
                for skipped in characters.by_ref() {
                    if skipped == '\n' {
                        plain.push('\n');
                        break;
                    }
                }
            }
            ('/', Some('*')) => {
                characters.next();
                let mut last = ' ';
                for skipped in characters.by_ref() {
                    if last == '*' && skipped == '/' {
                        break;
                    }
                    last = skipped;
                }
            }
            _ => plain.push(character),
        }
    }
    without_trailing_commas(&plain)
}

/// `text` without a comma that only white space separates from `}` or `]`.
fn without_trailing_commas(text: &str) -> String {
    let characters: Vec<char> = text.chars().collect();
    let mut plain = String::with_capacity(text.len());
    let mut in_string = false;
    let mut index = 0;
    while index < characters.len() {
        let character = characters[index];
        if character == '"' && (index == 0 || characters[index - 1] != '\\') {
            in_string = !in_string;
        }
        if character == ',' && !in_string {
            let next = characters[index + 1..]
                .iter()
                .find(|next| !next.is_whitespace());
            if matches!(next, Some('}' | ']')) {
                index += 1;
                continue;
            }
        }
        plain.push(character);
        index += 1;
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_trailing_commas_are_left_out() {
        let text = "// a\n{\n  \"a\": \"x // y\", /* b */\n  \"c\": [1, 2,],\n}\n";
        let value: Value = serde_json::from_str(&without_comments(text)).unwrap();
        assert_eq!(value["a"], "x // y");
        assert_eq!(value["c"][1], 2);
    }

    #[test]
    fn the_assets_folder_loses_its_leading_dot() {
        let value: Value = serde_json::from_str(&without_comments(include_str!(
            "../../../../examples/acme/c/wrangler.jsonc"
        )))
        .unwrap();
        assert_eq!(
            WranglerConfig::from_value(&value, "c/wrangler.jsonc")
                .unwrap()
                .assets,
            "dist"
        );
    }

    #[test]
    fn a_config_that_would_build_again_is_refused() {
        let value: Value = serde_json::from_str(
            r#"{"assets": {"directory": "dist"}, "build": {"command": "npm run build"}}"#,
        )
        .unwrap();
        let error = WranglerConfig::from_value(&value, "c/wrangler.json").unwrap_err();
        assert!(error.message.contains("build.command"), "{error}");
        let value: Value = serde_json::from_str(r#"{"main": "src/index.ts"}"#).unwrap();
        assert!(WranglerConfig::from_value(&value, "c/wrangler.json").is_err());
        let value: Value = serde_json::from_str(r#"{"assets": {"directory": "../x"}}"#).unwrap();
        assert!(WranglerConfig::from_value(&value, "c/wrangler.json").is_err());
    }
}
