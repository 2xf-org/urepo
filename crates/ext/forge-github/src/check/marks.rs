//! The marks of a commit: the artifact `urepo-marks` of a run on `main` for
//! that commit.
//!
//! Only `main` and the workflows on it can make such a run: a push to `main`
//! starts the workflows of `main`, and a dispatch on `main` starts the
//! workflow file that `main` holds. A branch can start neither with its own
//! files, and no API uploads an artifact to a run from outside it.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde::Deserialize;
use urepo_api::{Commit, ExtensionError, Marks};
use urepo_sys::Method;

use crate::api::Api;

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

#[derive(Deserialize)]
struct Run {
    id: u64,
    head_sha: String,
    head_branch: Option<String>,
    event: String,
}

#[derive(Deserialize)]
struct Artifacts {
    artifacts: Vec<Artifact>,
}

#[derive(Deserialize)]
struct Artifact {
    name: String,
    #[serde(default)]
    expired: bool,
    archive_download_url: String,
}

/// The marks of `commit`, from the newest run on `main` for it that left
/// them, or `None` when no run did.
pub(crate) async fn read(api: &Api<'_>, commit: &Commit) -> Result<Option<Marks>, ExtensionError> {
    let runs: Runs = api
        .get(&format!(
            "{}?head_sha={commit}&branch=main&status=completed&per_page=100",
            api.repository("/actions/runs")
        ))
        .await?;
    for run in runs.workflow_runs {
        let from_main = EVENTS.contains(&run.event.as_str())
            && run.head_sha == commit.as_str()
            && run.head_branch.as_deref() == Some("main");
        if !from_main {
            continue;
        }
        let artifacts: Artifacts = api
            .get(&format!(
                "{}?name={ARTIFACT}",
                api.repository(&format!("/actions/runs/{}/artifacts", run.id))
            ))
            .await?;
        let Some(artifact) = artifacts
            .artifacts
            .iter()
            .find(|artifact| artifact.name == ARTIFACT && !artifact.expired)
        else {
            continue;
        };
        let archive = api
            .send(Method::Get, &artifact.archive_download_url, None)
            .await?;
        return unpack(&archive.body).map(Some);
    }
    Ok(None)
}

/// The marks in the zip archive of the artifact.
fn unpack(archive: &[u8]) -> Result<Marks, ExtensionError> {
    let unreadable = |reason: String| {
        ExtensionError::new(format!(
            "the artifact {ARTIFACT} cannot be read: {reason}\n  fix: run the check of this commit on main again"
        ))
    };
    let mut zip = zip::ZipArchive::new(Cursor::new(archive))
        .map_err(|error| unreadable(error.to_string()))?;
    let mut text = String::new();
    zip.by_name(FILE)
        .map_err(|error| unreadable(error.to_string()))?
        .read_to_string(&mut text)
        .map_err(|error| unreadable(error.to_string()))?;
    let projects: BTreeMap<String, urepo_api::Mark> =
        serde_json::from_str(&text).map_err(|error| unreadable(error.to_string()))?;
    Ok(Marks { projects })
}
