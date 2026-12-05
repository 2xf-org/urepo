//! The Project primitive.

use serde::{Deserialize, Serialize};

use crate::{DeployConfig, ManifestFailure, ServicesConfig, Task, Tool, Workspace};

/// A folder that you test or deploy as one unit, with what urepo found and
/// what the file decides about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// The name, such as `a`: the name of its folder, or the shortest end of
    /// its path that no other project shares, such as `service/web`.
    pub name: String,
    /// The folder, from the root of the repository, with `/` between names.
    pub path: String,
    /// The language, such as `python`.
    pub lang: String,
    /// The workspace that holds it, as its language gave it.
    pub workspace: Workspace,
    /// What stands for the locked packages that it uses, or `None` when its
    /// language cannot tell.
    pub locked: Option<String>,
    /// The projects that it needs, by name, with where each link comes from.
    pub needs: Vec<Link>,
    /// How it is deployed, or `None` when it is not deployed.
    pub deploy: Option<DeployConfig>,
    /// The tasks, check tasks first in the order of `[check]`, then the
    /// others by name.
    pub tasks: Vec<Task>,
    /// Its local services, or `None` when it has none.
    pub services: Option<ServicesConfig>,
    /// The tool versions that only this project has, which win over
    /// `[tools]`.
    pub tools: Vec<Tool>,
    /// Why its manifest cannot be read, or `None` when it can. urepo fails
    /// each of its tasks, and skips each project that needs it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub failure: Option<ManifestFailure>,
}

impl Project {
    /// The task named `name`.
    #[must_use]
    pub fn task(&self, name: &str) -> Option<&Task> {
        self.tasks.iter().find(|task| task.name == name)
    }

    /// The name of its deploy extension, such as `wrangler`, or `None` when
    /// it is not deployed, or deployed by its own commands.
    #[must_use]
    pub fn deploy_extension(&self) -> Option<&str> {
        self.deploy.as_ref()?.extension.as_deref()
    }
}

/// That one project needs another.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Link {
    /// The name of the project that is needed.
    pub project: String,
    /// The file that states the link, such as `a/pyproject.toml`, or
    /// `urepo.toml` for `needs`.
    pub from: String,
    /// Whether the project needs the other only to run its tests, and not to
    /// build. Such a link can close a ring, and `^build` and `^test` do not
    /// follow it. The files of the other project are still part of what each
    /// task of the project reads.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub only_tests: bool,
}

/// Whether `name` can name a task, a tool, a language, or a deploy
/// extension, and be typed back: letters of any script, digits, `.`, `_`,
/// and `-`. It does not start with `-`, which starts an option. It is not
/// `.` or `..`, and not `all`, which names every project.
#[must_use]
pub fn is_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('-')
        && !matches!(name, "." | ".." | "all")
        && name
            .chars()
            .all(|character| character.is_alphanumeric() || "._-".contains(character))
}

/// Whether `name` can name a project or a repository: names that
/// [`is_name`] takes, with `/` between the names of a path ending.
#[must_use]
pub fn is_project_name(name: &str) -> bool {
    name.split('/').all(is_name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_that_cannot_be_typed_back_is_refused() {
        for name in ["a", "site.org", "service/web", "my_app-2", "caf\u{e9}"] {
            assert!(is_project_name(name), "{name}");
        }
        for name in [
            "", "all", "x:y", "p@q", "my app", "a//b", "/a", "a/..", ".", "-z",
        ] {
            assert!(!is_project_name(name), "{name}");
        }
    }
}
