//! The Project primitive.

use serde::{Deserialize, Serialize};

use crate::task::Task;

/// A folder that you test or deploy as one unit, with what urepo found and
/// what the file decides about it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Project {
    /// The name, such as `a`.
    pub name: String,
    /// The folder, from the root of the repository, with `/` between names.
    pub path: String,
    /// The language, such as `python`.
    pub lang: String,
    /// The projects that it needs, by name, with where each link comes from.
    pub needs: Vec<Link>,
    /// The deploy extension that deploys it, such as `wrangler`, or `None`
    /// when it is not deployed.
    pub deploy: Option<String>,
    /// The tasks, check tasks first in the order of `[check]`, then the
    /// others by name.
    pub tasks: Vec<Task>,
    /// The keys that the file sets for the project and that this urepo
    /// cannot run, such as `project.a.tools`.
    pub unsupported: Vec<String>,
}

impl Project {
    /// The task named `name`.
    #[must_use]
    pub fn task(&self, name: &str) -> Option<&Task> {
        self.tasks.iter().find(|task| task.name == name)
    }
}

/// That one project needs another.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Link {
    /// The project that is needed.
    pub project: String,
    /// The file that states the link, such as `a/pyproject.toml`, or
    /// `urepo.toml` for `needs`.
    pub from: String,
}
