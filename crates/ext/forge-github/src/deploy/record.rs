//! The record that a deploy trusts: what the deploy jobs of `main` left.
//!
//! Anyone with write access to a repository can make a GitHub deployment,
//! from any branch. So a deployment only shows a deploy to people, and names
//! the run of its job. A deploy job writes each deploy that it adds or
//! changes as `<id>.json` in the folder of `UREPO_DEPLOYS`, and uploads that
//! folder as an artifact `urepo-deploys-<environment>-<attempt>` of its run.
//! urepo trusts a deployment only through such an artifact, and only when
//! its run is a run of the deploy workflow of `main` for a deploy event. No
//! API uploads an artifact to a run from outside it. An artifact uploads
//! when its job ends, so a deploy that an artifact holds as running did not
//! end: it failed.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use serde::Deserialize;
use urepo_api::{DeployRecord, DeployState, ExtensionError};
use urepo_sys::{Kind, Method, Sys};

use super::DEPLOY_EVENTS;
use crate::api::Api;

/// The variable that names the folder where a deploy job writes its deploys.
pub(crate) const FOLDER: &str = "UREPO_DEPLOYS";

/// The start of the name of each artifact that holds deploys.
const ARTIFACT: &str = "urepo-deploys-";

/// The start of the name of the artifact of the job `finish`, which writes
/// each deploy that a job left running as `failed`. What the job of a deploy
/// wrote in the end wins over it.
const FINISH: &str = "urepo-deploys-finish-";

/// The path of the deploy workflow.
const WORKFLOW: &str = ".github/workflows/deploy.yml";

/// A run of GitHub Actions, as far as urepo reads it.
#[derive(Deserialize)]
struct Listed {
    path: String,
    head_branch: Option<String>,
    event: String,
    status: Option<String>,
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

/// What one run of the deploy workflow left.
#[derive(Clone, Debug, Default)]
pub(crate) struct Run {
    /// Whether it is a run of the deploy workflow of `main` for a deploy
    /// event. urepo reads nothing else of a run that is not.
    pub(crate) trusted: bool,
    /// Whether the run ended.
    pub(crate) completed: bool,
    /// Whether the deploys of the run can still be read: an artifact of it
    /// has not expired, or it is the run of this job.
    pub(crate) readable: bool,
    /// Each deploy that the run wrote, by the id of its deployment.
    pub(crate) deploys: BTreeMap<String, DeployRecord>,
}

/// What the run `id` left. `own` is the folder of this job when `id` is
/// the run of this job, whose deploys are not uploaded yet.
pub(crate) async fn run(
    api: &Api<'_>,
    sys: &dyn Sys,
    id: &str,
    own: Option<&Path>,
) -> Result<Run, ExtensionError> {
    let listed: Listed = api
        .get(&api.repository(&format!("/actions/runs/{id}")))
        .await?;
    let trusted = listed.path == WORKFLOW
        && listed.head_branch.as_deref() == Some("main")
        && DEPLOY_EVENTS.contains(&listed.event.as_str());
    if !trusted {
        return Ok(Run::default());
    }
    let mut run = Run {
        trusted,
        completed: listed.status.as_deref() == Some("completed"),
        ..Run::default()
    };
    let artifacts: Artifacts = api
        .get(&format!(
            "{}?per_page=100",
            api.repository(&format!("/actions/runs/{id}/artifacts"))
        ))
        .await?;
    let mut ours: Vec<Artifact> = artifacts
        .artifacts
        .into_iter()
        .filter(|artifact| artifact.name.starts_with(ARTIFACT) && !artifact.expired)
        .collect();
    ours.sort_by_key(|artifact| !artifact.name.starts_with(FINISH));
    for artifact in ours {
        let archive = api
            .send(Method::Get, &artifact.archive_download_url, None)
            .await?;
        run.readable = true;
        for mut deploy in unpack(id, &artifact.name, &archive.body)? {
            if deploy.state != DeployState::Running {
                run.deploys.insert(deploy.id.clone(), deploy);
            } else if !run.deploys.contains_key(&deploy.id) {
                deploy.state = DeployState::Failed;
                run.deploys.insert(deploy.id.clone(), deploy);
            }
        }
    }
    if let Some(folder) = own {
        run.readable = true;
        for deploy in written(sys, folder)? {
            run.deploys.insert(deploy.id.clone(), deploy);
        }
    }
    Ok(run)
}

/// The deploys in the zip archive of the artifact `name` of the run `run`.
fn unpack(run: &str, name: &str, archive: &[u8]) -> Result<Vec<DeployRecord>, ExtensionError> {
    let unreadable = |reason: String| {
        ExtensionError::new(format!(
            "the deploys that run {run} of the deploy workflow wrote cannot be read: {reason}\n  fix: delete the artifact {name} of run {run} on GitHub, and deploy to that environment again"
        ))
    };
    let mut zip = zip::ZipArchive::new(Cursor::new(archive))
        .map_err(|error| unreadable(error.to_string()))?;
    let mut deploys = Vec::new();
    for index in 0..zip.len() {
        let mut file = zip
            .by_index(index)
            .map_err(|error| unreadable(error.to_string()))?;
        let json = file
            .name()
            .map_err(|error| unreadable(error.to_string()))?
            .ends_with(".json");
        if !json {
            continue;
        }
        let mut text = String::new();
        file.read_to_string(&mut text)
            .map_err(|error| unreadable(error.to_string()))?;
        deploys.push(serde_json::from_str(&text).map_err(|error| unreadable(error.to_string()))?);
    }
    Ok(deploys)
}

/// The deploys that this job wrote in `folder`.
fn written(sys: &dyn Sys, folder: &Path) -> Result<Vec<DeployRecord>, ExtensionError> {
    let entries = match sys.list(folder) {
        Ok(entries) => entries,
        Err(urepo_sys::Error::NotFound { .. }) => return Ok(Vec::new()),
        Err(error) => return Err(cannot_write(folder, &error)),
    };
    entries
        .into_iter()
        .filter(|entry| entry.kind == Kind::File && entry.name.ends_with(".json"))
        .map(|entry| {
            let path = folder.join(&entry.name);
            let bytes = sys
                .read(&path)
                .map_err(|error| cannot_write(&path, &error))?;
            serde_json::from_slice(&bytes).map_err(|error| {
                ExtensionError::new(format!(
                    "{} cannot be read: {error}\n  fix: remove it, and deploy again",
                    path.display()
                ))
            })
        })
        .collect()
}

/// The folder of this job, from `UREPO_DEPLOYS`, or `None` outside a deploy
/// job.
pub(crate) fn folder(sys: &dyn Sys) -> Option<PathBuf> {
    sys.variable(FOLDER)
        .filter(|folder| !folder.trim().is_empty())
        .map(PathBuf::from)
}

/// Writes `deploy` as `<id>.json` in `folder`, in place of what was there.
pub(crate) fn write(
    sys: &dyn Sys,
    folder: &Path,
    deploy: &DeployRecord,
) -> Result<(), ExtensionError> {
    let path = folder.join(format!("{}.json", deploy.id));
    let next = folder.join(format!("{}.json.next", deploy.id));
    let bytes = serde_json::to_vec(deploy).expect("a deploy is JSON");
    sys.remove(&next)
        .map_err(|error| cannot_write(&next, &error))?;
    sys.write_new(&next, &bytes)
        .map_err(|error| cannot_write(&next, &error))?;
    sys.rename(&next, &path)
        .map_err(|error| cannot_write(&path, &error))
}

/// Sets the state of the deploy `id` that this job wrote in `folder`. A
/// deploy that another job wrote is in the record of that job, and stays.
pub(crate) fn set_state(
    sys: &dyn Sys,
    folder: &Path,
    id: &str,
    state: DeployState,
) -> Result<(), ExtensionError> {
    let path = folder.join(format!("{id}.json"));
    let bytes = match sys.read(&path) {
        Ok(bytes) => bytes,
        Err(urepo_sys::Error::NotFound { .. }) => return Ok(()),
        Err(error) => return Err(cannot_write(&path, &error)),
    };
    let mut deploy: DeployRecord = serde_json::from_slice(&bytes).map_err(|error| {
        ExtensionError::new(format!(
            "{} cannot be read: {error}\n  fix: remove it, and deploy again",
            path.display()
        ))
    })?;
    deploy.state = state;
    write(sys, folder, &deploy)
}

fn cannot_write(path: &Path, error: &urepo_sys::Error) -> ExtensionError {
    ExtensionError::new(format!(
        "urepo cannot keep the deploys of this job in {}: {error}\n  fix: set {FOLDER} to a folder that the job can write",
        path.display()
    ))
}
