//! What every extension needs to answer one question: workspace files,
//! manifest reading, processes, and errors.

use std::fmt::Display;
use std::path::Path;

use serde::de::DeserializeOwned;
use urepo_old_core::config::TaskTable;
use urepo_old_core::extension::{ExtensionError, Question};
use urepo_old_core::model::{ExtensionName, Pattern, relative_path};
use urepo_sys::{Command, Error, Kind, OperatingSystem, Sys, Variables};

use crate::members::{self, Expanded};

/// Whether an ancestor-file search checks the project folder itself or only
/// folders strictly above it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileScope {
    /// Every ancestor folder from the workspace root down to the project folder.
    Ancestors,
    /// Only ancestor folders strictly above the project folder.
    StrictAncestors,
}

/// Normalizes a workspace-relative folder path: `.` becomes the empty string,
/// and leading `./` or trailing `/` are trimmed.
pub(crate) fn normalize_folder(folder: &str) -> &str {
    let trimmed = folder.strip_prefix("./").unwrap_or(folder);
    let trimmed = trimmed.trim_end_matches('/');
    if trimmed == "." { "" } else { trimmed }
}

/// Ancestor folders from the workspace root (`""`) down to `folder` inclusive.
pub(crate) fn ancestors(folder: &str) -> Vec<String> {
    let normalized = normalize_folder(folder);
    let mut chain = vec![String::new()];
    if normalized.is_empty() {
        return chain;
    }
    let mut current = String::new();
    for segment in normalized.split('/') {
        if !current.is_empty() {
            current.push('/');
        }
        current.push_str(segment);
        chain.push(current.clone());
    }
    chain
}

/// Resolves a relative path `target` against `from_folder` within the
/// workspace root, returning `None` when `target` is empty, absolute, or
/// climbs above the workspace root.
pub(crate) fn resolve_relative(from_folder: &str, target: &str) -> Option<String> {
    let target = target.trim();
    if target.is_empty() || target.starts_with('/') || target.starts_with('\\') {
        return None;
    }
    // Reject Windows drive-letter paths like `C:\foo` or `C:/foo`.
    if target.as_bytes().get(1) == Some(&b':')
        && target
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
    {
        return None;
    }
    let base = normalize_folder(from_folder);
    let mut parts: Vec<&str> = if base.is_empty() {
        Vec::new()
    } else {
        base.split('/').collect()
    };
    for segment in target.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            other => parts.push(other),
        }
    }
    Some(parts.join("/"))
}

/// Sorts workspace-relative folders shallowest first, breaking ties
/// lexicographically so parent workspace roots precede nested folders.
pub(crate) fn depth_sorted(folders: &mut [String]) {
    folders.sort_by(|left, right| {
        let depth = |path: &str| {
            if path.is_empty() {
                0
            } else {
                path.matches('/').count() + 1
            }
        };
        depth(left).cmp(&depth(right)).then_with(|| left.cmp(right))
    });
}

/// The caller's variables that a process answering `discover`, `tasks` or
/// `inputs` sees: those that find its tools. Those answers are stored, so
/// they must not depend on a variable that nothing records.
const RECORDED: [&str; 8] = [
    "PATH",
    "HOME",
    "USERPROFILE",
    "TMPDIR",
    "CARGO_HOME",
    "RUSTUP_HOME",
    "RUSTUP_TOOLCHAIN",
    "LANG",
];

/// Additional Windows variables needed by tool processes answering extension
/// questions (for temporary files and executable extensions).
const WINDOWS_RECORDED: [&str; 3] = ["TEMP", "TMP", "PATHEXT"];

/// The variables of a process whose answer is stored. A release question
/// sees [`Variables::all`] instead: it runs in the release job, the only
/// environment holding deployment credentials, as an inline release command
/// does.
pub(crate) fn recorded(sys: &dyn Sys) -> Variables {
    let variables = Variables::only(sys, &RECORDED);
    if sys.platform().operating_system == OperatingSystem::Windows {
        variables.with_caller(sys, &WINDOWS_RECORDED)
    } else {
        variables
    }
}

/// The built-in extension name `text`, which the caller knows is valid.
pub(crate) fn name(text: &str) -> ExtensionName {
    text.parse().expect("a built-in extension has a valid name")
}

/// A standard extension-supplied task with default inputs (`[".", "^"]`) and
/// no declared outputs.
pub(crate) fn default_task(run: String, description: impl Into<String>) -> TaskTable {
    TaskTable {
        run: vec![run],
        description: Some(description.into()),
        inputs: Some(Pattern::defaults()),
        outputs: Some(Vec::new()),
        ..TaskTable::default()
    }
}

/// An extension answering one question in one workspace.
pub(crate) struct Asking<'call> {
    /// The extension, named in every error.
    pub(crate) extension: &'call ExtensionName,
    /// The question, named in every error.
    pub(crate) question: Question,
    /// The world.
    pub(crate) sys: &'call dyn Sys,
    /// The absolute workspace root.
    pub(crate) root: &'call Path,
}

/// What a finished process wrote and how it ended.
pub(crate) struct Answered {
    /// The standard output.
    pub(crate) stdout: Vec<u8>,
    /// Why the process did not succeed, or `None` when it did.
    pub(crate) failure: Option<String>,
}

impl Asking<'_> {
    /// The error for a question the extension tried and failed to answer.
    pub(crate) fn failed(&self, reason: impl Display) -> ExtensionError {
        ExtensionError::Failed {
            extension: self.extension.clone(),
            question: self.question,
            reason: reason.to_string(),
        }
    }

    /// Whether `relative` is a file of the workspace.
    pub(crate) fn is_file(&self, relative: &str) -> bool {
        matches!(
            self.sys.metadata(&self.root.join(relative)),
            Ok(Some(metadata)) if metadata.kind == Kind::File
        )
    }

    /// Whether `relative` is a folder of the workspace.
    pub(crate) fn is_folder(&self, relative: &str) -> bool {
        matches!(
            self.sys.metadata(&self.root.join(relative)),
            Ok(Some(metadata)) if metadata.kind == Kind::Folder
        )
    }

    /// Collects existing files matching `candidates` across ancestor folders
    /// from the workspace root down to `folder`, respecting each candidate's
    /// [`FileScope`].
    pub(crate) fn ancestor_files(
        &self,
        folder: &str,
        candidates: &[(&str, FileScope)],
    ) -> Vec<String> {
        let current = normalize_folder(folder);
        let mut found = Vec::new();
        for ancestor in ancestors(current) {
            let is_current = ancestor == current;
            for (name, scope) in candidates {
                if *scope == FileScope::StrictAncestors && is_current {
                    continue;
                }
                let path = relative_path::join(&ancestor, name);
                if self.is_file(&path) && !found.contains(&path) {
                    found.push(path);
                }
            }
        }
        found
    }

    /// The text of a file, or `None` when the workspace has no such file.
    pub(crate) fn text(&self, relative: &str) -> Result<Option<String>, ExtensionError> {
        match self.sys.read(&self.root.join(relative)) {
            Ok(bytes) => String::from_utf8(bytes)
                .map(Some)
                .map_err(|_| self.failed(format!("{relative} is not UTF-8 text"))),
            Err(Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(self.failed(error)),
        }
    }

    /// A TOML file read as `T`, or `None` when the workspace has no such
    /// file.
    pub(crate) fn toml<T: DeserializeOwned>(
        &self,
        relative: &str,
    ) -> Result<Option<T>, ExtensionError> {
        let Some(text) = self.text(relative)? else {
            return Ok(None);
        };
        toml_edit::de::from_str(&text).map(Some).map_err(|error| {
            self.failed(format!(
                "{relative} is not a manifest urepo can read: {error}"
            ))
        })
    }

    /// A JSON file read as `T`, or `None` when the workspace has no such
    /// file.
    pub(crate) fn json<T: DeserializeOwned>(
        &self,
        relative: &str,
    ) -> Result<Option<T>, ExtensionError> {
        let Some(text) = self.text(relative)? else {
            return Ok(None);
        };
        serde_json::from_str(&text).map(Some).map_err(|error| {
            self.failed(format!(
                "{relative} is not a manifest urepo can read: {error}"
            ))
        })
    }

    /// Expands workspace-member `patterns` relative to `base` against an
    /// already walked folder list, returning matched and explicitly excluded
    /// workspace-relative folders.
    pub(crate) fn expand_members_in(
        &self,
        base: &str,
        folders: &[String],
        patterns: &[String],
        source: &str,
    ) -> Result<Expanded, ExtensionError> {
        let base = normalize_folder(base);
        let relative_folders: Vec<String> = if base.is_empty() {
            folders.to_vec()
        } else {
            let prefix = format!("{base}/");
            folders
                .iter()
                .filter_map(|folder| folder.strip_prefix(&prefix).map(str::to_owned))
                .collect()
        };
        let expanded = members::expand(&relative_folders, patterns)
            .map_err(|reason| self.failed(format!("{source}: {reason}")))?;
        let reattach = |list: Vec<String>| -> Vec<String> {
            if base.is_empty() {
                list
            } else {
                list.into_iter()
                    .map(|folder| relative_path::join(base, &folder))
                    .collect()
            }
        };
        Ok(Expanded {
            included: reattach(expanded.included),
            excluded: reattach(expanded.excluded),
        })
    }

    /// Runs `command` and waits for it to end. A failure is its standard
    /// error, or how it ended when it wrote none.
    pub(crate) async fn run(&self, command: Command) -> Result<Answered, ExtensionError> {
        let mut child = self
            .sys
            .spawn(command)
            .map_err(|error| self.failed(error))?;
        let finished = child.finish().await.map_err(|error| self.failed(error))?;
        let stderr = String::from_utf8_lossy(&finished.stderr())
            .trim()
            .to_owned();
        let failure = (!finished.exit.success()).then(|| {
            if stderr.is_empty() {
                finished.exit.to_string()
            } else {
                stderr
            }
        });
        Ok(Answered {
            stdout: finished.stdout(),
            failure,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use urepo_sys::sim::World;

    use super::*;

    fn asking<'call>(sys: &'call dyn Sys, extension: &'call ExtensionName) -> Asking<'call> {
        Asking {
            extension,
            question: Question::Discover,
            sys,
            root: Path::new("/work"),
        }
    }

    #[test]
    fn resolve_relative_normalizes_and_rejects_escapes() {
        assert_eq!(
            resolve_relative("apps/billing", "../../packages/shared"),
            Some("packages/shared".to_owned())
        );
        assert_eq!(
            resolve_relative("apps/billing", "./sub/"),
            Some("apps/billing/sub".to_owned())
        );
        assert_eq!(resolve_relative("apps", ".."), Some(String::new()));
        assert_eq!(resolve_relative("apps", "../.."), None);
        assert_eq!(resolve_relative("apps", "/abs/path"), None);
        assert_eq!(resolve_relative("apps", r"C:\win\path"), None);
        assert_eq!(resolve_relative("apps", ""), None);
    }

    #[test]
    fn depth_sorted_orders_shallowest_first() {
        let mut folders = vec![
            "apps/portal/packages/ui".to_owned(),
            "packages/core".to_owned(),
            String::new(),
            "apps".to_owned(),
        ];
        depth_sorted(&mut folders);
        assert_eq!(
            folders,
            ["", "apps", "packages/core", "apps/portal/packages/ui"]
        );
    }

    #[test]
    fn ancestor_files_respects_inclusive_and_strict_scopes() {
        let mut world = World::new(0);
        world.files_mut().write("/work/Cargo.toml", "");
        world.files_mut().write("/work/rust-toolchain.toml", "");
        world.files_mut().write("/work/services/a/Cargo.toml", "");
        world.files_mut().write("/work/services/a/Cargo.lock", "");
        world
            .files_mut()
            .write("/work/services/a/crates/api/Cargo.toml", "");
        let ext_name = name("cargo");
        let files = world
            .run(async |sys| {
                asking(sys, &ext_name).ancestor_files(
                    "services/a/crates/api",
                    &[
                        ("Cargo.lock", FileScope::Ancestors),
                        ("Cargo.toml", FileScope::StrictAncestors),
                        ("rust-toolchain.toml", FileScope::Ancestors),
                    ],
                )
            })
            .finished()
            .unwrap();
        assert_eq!(
            files,
            [
                "Cargo.toml",
                "rust-toolchain.toml",
                "services/a/Cargo.lock",
                "services/a/Cargo.toml",
            ]
        );
    }
}
