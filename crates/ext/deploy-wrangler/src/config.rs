//! The wrangler config of a project: `wrangler.jsonc`, `wrangler.json`, or
//! `wrangler.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::Value;
use urepo_api::ExtensionError;
use urepo_sys::{Error, Sys};

/// The names of a wrangler config, in the order that wrangler reads them.
const FILES: [&str; 3] = ["wrangler.jsonc", "wrangler.json", "wrangler.toml"];

/// What the extension reads of a wrangler config.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WranglerConfig {
    /// `assets.directory`, as names below the folder of the project, such
    /// as `dist`, or `None` for a Worker with no assets.
    pub(crate) assets: Option<String>,
    /// `main`, the script of the Worker, as names below the folder of the
    /// project, such as `dist/index.js`, or `None` for a site of assets
    /// only.
    pub(crate) main: Option<String>,
    /// The hosts of the routes of each environment, from `env.<name>.routes`
    /// and `env.<name>.route`. A pattern with a `*` names no one host, and is
    /// left out.
    pub(crate) hosts: BTreeMap<String, Vec<String>>,
}

impl WranglerConfig {
    /// The config in `folder`, the folder of the project at `path`.
    ///
    /// # Errors
    ///
    /// When the project has no config, when it cannot be read, when it has
    /// neither `assets.directory` nor `main`, when one of them lies outside
    /// the folder of the project, and when it has a `build.command`, which
    /// `wrangler deploy` would build again.
    pub(crate) fn read(sys: &dyn Sys, folder: &Path, path: &str) -> Result<Self, ExtensionError> {
        for name in FILES {
            let bytes = match sys.read(&folder.join(name)) {
                Ok(bytes) => bytes,
                Err(Error::NotFound { .. }) => continue,
                Err(error) => {
                    return Err(ExtensionError::new(format!(
                        "{error}\n  fix: let urepo read {path}/{name}, then try again"
                    )));
                }
            };
            let shown = format!("{path}/{name}");
            let text = String::from_utf8_lossy(&bytes);
            let value = if name.ends_with(".toml") {
                toml_edit::de::from_str::<Value>(&text).map_err(|error| error.to_string())
            } else {
                serde_json::from_str::<Value>(&without_comments(&text))
                    .map_err(|error| error.to_string())
            }
            .map_err(|reason| {
                ExtensionError::new(format!(
                    "{shown} cannot be read: {reason}\n  fix: correct {shown}"
                ))
            })?;
            return Self::from_value(&value, &shown);
        }
        Err(ExtensionError::new(format!(
            "{path} has no wrangler config\n  fix: add {path}/wrangler.jsonc with assets.directory"
        )))
    }

    fn from_value(value: &Value, shown: &str) -> Result<Self, ExtensionError> {
        if value.pointer("/build/command").is_some() {
            return Err(ExtensionError::new(format!(
                "{shown} has build.command, so wrangler deploy would build again\n  fix: remove build.command, and let the build task make the files"
            )));
        }
        let directory = value.pointer("/assets/directory").and_then(Value::as_str);
        let script = value.get("main").and_then(Value::as_str);
        if directory.is_none() && script.is_none() {
            return Err(ExtensionError::new(format!(
                "{shown} has no assets.directory and no main\n  fix: add \"assets\": {{ \"directory\": \"./dist\" }}"
            )));
        }
        let assets = directory
            .map(|directory| {
                inside(directory).ok_or_else(|| {
                    ExtensionError::new(format!(
                        "{shown} has assets.directory {directory}, outside the folder of the project\n  fix: set assets.directory in {shown} to a folder of the project, such as dist"
                    ))
                })
            })
            .transpose()?;
        let main = script
            .map(|script| {
                inside(script).ok_or_else(|| {
                    ExtensionError::new(format!(
                        "{shown} has main {script}, outside the folder of the project\n  fix: set main in {shown} to a file that the build task writes, such as dist/index.js"
                    ))
                })
            })
            .transpose()?;
        let hosts = value
            .get("env")
            .and_then(Value::as_object)
            .map(|environments| {
                environments
                    .iter()
                    .map(|(name, environment)| (name.clone(), hosts(environment)))
                    .collect()
            })
            .unwrap_or_default();
        Ok(Self {
            assets,
            main,
            hosts,
        })
    }
}

impl WranglerConfig {
    /// What the build keeps, each with its key: the assets folder and the
    /// script of the Worker, as paths below the folder of the project.
    pub(crate) fn kept(&self) -> Vec<(&'static str, &str)> {
        let mut kept = Vec::new();
        if let Some(assets) = &self.assets {
            kept.push(("assets.directory", assets.as_str()));
        }
        if let Some(main) = &self.main {
            kept.push(("main", main.as_str()));
        }
        kept
    }
}

/// `directory` as a path of names below the folder of the project, such as
/// `dist`, or `None` when it is empty, absolute, or has a `..`.
pub(crate) fn inside(directory: &str) -> Option<String> {
    if directory.starts_with(['/', '\\']) || directory.contains(':') {
        return None;
    }
    let mut names = Vec::new();
    for name in directory.split(['/', '\\']) {
        match name {
            "" | "." => {}
            ".." => return None,
            name => names.push(name),
        }
    }
    (!names.is_empty()).then(|| names.join("/"))
}

/// The hosts of the routes of one environment of a wrangler config.
fn hosts(environment: &Value) -> Vec<String> {
    let routes = environment
        .get("routes")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .chain(environment.get("route"));
    let mut hosts: Vec<String> = routes
        .filter_map(|route| route.as_str().or_else(|| route.get("pattern")?.as_str()))
        .filter_map(|pattern| {
            let host = pattern.split('/').next().unwrap_or(pattern).trim();
            (!host.is_empty() && !host.contains('*')).then(|| host.to_owned())
        })
        .collect();
    hosts.dedup();
    hosts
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
                .assets
                .as_deref(),
            Some("dist")
        );
    }

    #[test]
    fn the_hosts_of_each_environment_come_from_its_routes() {
        let value: Value = serde_json::from_str(
            r#"{"assets": {"directory": "build"}, "env": {
                "dev": {"routes": [{"pattern": "dev.example.org", "custom_domain": true}]},
                "qa": {"route": "qa.example.org/*"},
                "prod": {"routes": ["*.example.org/*", "example.org/*"]}
            }}"#,
        )
        .unwrap();
        let hosts = WranglerConfig::from_value(&value, "c/wrangler.json")
            .unwrap()
            .hosts;
        assert_eq!(hosts["dev"], ["dev.example.org"]);
        assert_eq!(hosts["qa"], ["qa.example.org"]);
        assert_eq!(hosts["prod"], ["example.org"]);
    }

    #[test]
    fn a_config_that_would_build_again_is_refused() {
        let value: Value = serde_json::from_str(
            r#"{"assets": {"directory": "dist"}, "build": {"command": "npm run build"}}"#,
        )
        .unwrap();
        let error = WranglerConfig::from_value(&value, "c/wrangler.json").unwrap_err();
        assert!(error.to_string().contains("build.command"), "{error}");
        let value: Value = serde_json::from_str(r#"{"main": "../index.js"}"#).unwrap();
        let error = WranglerConfig::from_value(&value, "c/wrangler.json").unwrap_err();
        assert!(
            error.to_string().contains("has main ../index.js"),
            "{error}"
        );
        let value: Value = serde_json::from_str(r#"{"name": "c"}"#).unwrap();
        let error = WranglerConfig::from_value(&value, "c/wrangler.json").unwrap_err();
        assert!(
            error
                .to_string()
                .contains("no assets.directory and no main"),
            "{error}"
        );
        for directory in [
            "../x",
            "dist/../../..",
            "/etc",
            "C:/x",
            "\\\\host\\x",
            ".",
            "",
        ] {
            let value = serde_json::json!({"assets": {"directory": directory}});
            let error = WranglerConfig::from_value(&value, "c/wrangler.json").unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("outside the folder of the project"),
                "{directory}: {error}"
            );
        }
    }
}
