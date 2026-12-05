//! Which runs of GitHub Actions urepo trusts: a run of a workflow file of
//! the repository, for an event that runs the files of `main`, whose head
//! commit is on `main`.
//!
//! A commit is on `main` when `main` itself pointed at it: it is on the
//! first-parent line of `main` in the history of this clone. GitHub names
//! the branch of a run, and a tag or a branch named `main` gives the same
//! name, so the name alone counts for nothing. A tag on a commit of a
//! branch runs the files of that branch, and that commit is never on the
//! line of `main`, not even after a merge. Each run is found by its number
//! in the lists of this repository, so no text of a deployment or an
//! artifact can lead urepo to a run of another repository.

use std::collections::BTreeSet;
use std::path::Path;

use serde::Deserialize;
use urepo_api::ExtensionError;
use urepo_sys::Sys;

use crate::api::Api;
use crate::settings;

/// The refs of `main` in a clone, the remote one first.
const MAIN: [&str; 2] = ["refs/remotes/origin/main", "refs/heads/main"];

/// A run of GitHub Actions, as far as urepo reads it.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Run {
    pub(crate) id: u64,
    #[serde(default)]
    pub(crate) path: String,
    pub(crate) head_sha: String,
    #[serde(default)]
    pub(crate) head_branch: Option<String>,
    pub(crate) event: String,
}

impl Run {
    /// Whether it is a run of the workflow at `path` for one of `events`,
    /// on `main`, whose head commit is on `line`.
    pub(crate) fn trusted(&self, path: &str, events: &[&str], line: &BTreeSet<String>) -> bool {
        self.path == path
            && events.contains(&self.event.as_str())
            && self.head_branch.as_deref() == Some("main")
            && line.contains(&self.head_sha)
    }
}

/// The run with the number `id` of this repository.
pub(crate) async fn run(api: &Api<'_>, id: u64) -> Result<Run, ExtensionError> {
    api.get(&api.repository(&format!("/actions/runs/{id}")))
        .await
}

/// Each commit that `main` pointed at, from the first-parent line of `main`
/// in the clone at `root`.
///
/// # Errors
///
/// When the clone has no `main`.
pub(crate) async fn main_line(
    sys: &dyn Sys,
    root: &Path,
) -> Result<BTreeSet<String>, ExtensionError> {
    for reference in MAIN {
        let listed =
            settings::output(sys, root, "git", &["rev-list", "--first-parent", reference]).await;
        if let Some(listed) = listed {
            return Ok(listed.lines().map(str::to_owned).collect());
        }
    }
    Err(ExtensionError::new(
        "urepo cannot read the history of main in this clone\n  fix: git fetch origin main",
    ))
}
