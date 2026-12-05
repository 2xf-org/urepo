//! The marks of a commit: the artifact `urepo-marks` of a trusted run of
//! the check workflow for that commit.
//!
//! Only `main` and the workflows on it can make such a run: a push to `main`
//! starts the workflows of `main`, and a dispatch on `main` starts the
//! workflow file that `main` holds. A branch can start neither with its own
//! files, and no API uploads an artifact to a run from outside it. The job
//! itself writes the marks only when its ref is the branch `main`.

use std::collections::BTreeMap;

use serde::Deserialize;
use urepo_api::{Commit, ExtensionError, Marks};

use crate::GitHub;
use crate::artifact;
use crate::trust::Run;

/// The check workflow.
const WORKFLOW: &str = ".github/workflows/check.yml";

/// The events whose runs on `main` run the workflow files of `main`.
const EVENTS: [&str; 2] = ["push", "workflow_dispatch"];

/// The name of the artifact that holds the marks.
const ARTIFACT: &str = "urepo-marks";

/// The file in the artifact.
const FILE: &str = "marks.json";

#[derive(Deserialize)]
struct Runs {
    workflow_runs: Vec<Run>,
}

/// The marks of `commit`, from the newest trusted run of the check
/// workflow for it that left them, or `None` when no run did. A commit that
/// is not on `main` has none.
pub(crate) async fn read(
    forge: &GitHub,
    sys: &dyn urepo_sys::Sys,
    commit: &Commit,
) -> Result<Option<Marks>, ExtensionError> {
    let api = forge.api(sys).await?;
    let line = forge.main_line(sys).await?;
    if !line.contains(commit.as_str()) {
        return Ok(None);
    }
    let runs: Runs = api
        .get(&format!(
            "{}?head_sha={commit}&branch=main&status=completed&per_page=100",
            api.repository("/actions/workflows/check.yml/runs")
        ))
        .await?;
    for run in runs.workflow_runs {
        if run.head_sha != commit.as_str() || !run.trusted(WORKFLOW, &EVENTS, line) {
            continue;
        }
        let artifacts = artifact::of_run(&api, run.id, ARTIFACT).await?;
        let Some(found) = artifacts
            .iter()
            .find(|found| found.name == ARTIFACT && !found.expired)
        else {
            continue;
        };
        let fix = "run the check of this commit on main again";
        let files = artifact::json_files(&api, found, fix).await?;
        let Some((_, text)) = files.iter().find(|(name, _)| name == FILE) else {
            return Err(ExtensionError::new(format!(
                "the artifact {ARTIFACT} holds no {FILE}\n  fix: {fix}"
            )));
        };
        let projects: BTreeMap<String, urepo_api::Mark> =
            serde_json::from_str(text).map_err(|error| {
                ExtensionError::new(format!(
                    "the artifact {ARTIFACT} cannot be read: {error}\n  fix: {fix}"
                ))
            })?;
        return Ok(Some(Marks { projects }));
    }
    Ok(None)
}
