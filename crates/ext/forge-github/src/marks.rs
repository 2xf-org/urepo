//! The marks of a commit: the artifact `urepo-marks` of the run of the check
//! workflow for a push of the commit to `main`.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use serde::Deserialize;
use urepo_api::{Commit, ExtensionError, Marks};
use urepo_sys::Method;

use crate::api::Api;

/// The path of the check workflow, as GitHub names it in a run.
const CHECK_WORKFLOW: &str = ".github/workflows/check.yml";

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
    path: String,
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

/// The marks of `commit`, from the newest run of the check workflow for a
/// push of it to `main` that left them, or `None` when no run did.
pub(crate) async fn read(api: &Api<'_>, commit: &Commit) -> Result<Option<Marks>, ExtensionError> {
    let runs: Runs = api
        .get(&format!(
            "{}?head_sha={commit}&branch=main&event=push&status=completed&per_page=100",
            api.repository("/actions/workflows/check.yml/runs")
        ))
        .await?;
    for run in runs.workflow_runs {
        let from_main = run.path == CHECK_WORKFLOW
            && run.head_sha == commit.as_str()
            && run.head_branch.as_deref() == Some("main")
            && run.event == "push";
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
        ExtensionError::new(format!("the artifact {ARTIFACT} cannot be read: {reason}"))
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
