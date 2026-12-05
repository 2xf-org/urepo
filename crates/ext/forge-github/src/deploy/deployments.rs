//! Deploys as GitHub deployments: the task `urepo:<project>`, the run of
//! the deploy job in the payload, and the newest status, for people to see.
//! What urepo trusts of a deploy is in the artifact of its run, in
//! `record`, and urepo never reads a deployment to find it.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::{Value, json};
use urepo_api::{DeployRecord, DeployState, ExtensionError};
use urepo_sys::Sys;

use super::record::{self, Uploaded};
use crate::GitHub;
use crate::api::Api;

/// What the trusted runs uploaded, by environment. One command reads each
/// environment one time.
pub(crate) type Runs = Mutex<BTreeMap<String, Uploaded>>;

#[derive(Deserialize)]
struct Created {
    id: u64,
}

/// The task of the deployments of `project`.
fn task(project: &str) -> String {
    format!("urepo:{project}")
}

/// The deploys of `project` to `environment`, newest first, as the trusted
/// runs of the deploy workflow left them, with those that this job wrote in
/// `own`. When the deploys of a trusted run expired, urepo cannot know
/// them, nor what ran before them, so the list ends there. Leaving a deploy
/// out can only make a rule refuse more.
pub(crate) async fn list(
    forge: &GitHub,
    sys: &dyn Sys,
    own: Option<&Path>,
    project: &str,
    environment: &str,
) -> Result<Vec<DeployRecord>, ExtensionError> {
    let cached = forge
        .runs
        .lock()
        .expect("no reader panics")
        .get(environment)
        .cloned();
    let uploaded = match cached {
        Some(uploaded) => uploaded,
        None => {
            let uploaded = record::uploaded(forge, sys, environment).await?;
            forge
                .runs
                .lock()
                .expect("no reader panics")
                .insert(environment.to_owned(), uploaded.clone());
            uploaded
        }
    };
    let written = match own {
        Some(folder) => record::written(sys, folder)?,
        None => Vec::new(),
    };
    Ok(record::of(&uploaded, written, project, environment))
}

/// Creates a GitHub deployment of `deployment`, with its state as its first
/// status, and returns its id. In a job, the payload names the run of the
/// job, `GITHUB_RUN_ID`, where urepo finds the deploy that it trusts, and
/// the job writes the deploy in `folder`, which it uploads to that run.
pub(crate) async fn add(
    api: &Api<'_>,
    sys: &dyn Sys,
    deployment: &DeployRecord,
    run: Option<String>,
    folder: Option<&Path>,
) -> Result<String, ExtensionError> {
    let build = &deployment.build;
    let body = json!({
        "ref": build.commit.as_str(),
        "task": task(&build.project),
        "environment": deployment.environment,
        "payload": {
            "build": build.digest,
            "keep": build.keep,
            "image": build.image,
            "by": deployment.by,
            "force": deployment.force,
            "run_id": run,
        },
        "description": format!("urepo deploys {}", build.project),
        "auto_merge": false,
        "required_contexts": [],
    });
    let created: Created = api.post(&api.repository("/deployments"), &body).await?;
    let id = created.id.to_string();
    if let Some(folder) = folder {
        let written = DeployRecord {
            id: id.clone(),
            ..deployment.clone()
        };
        record::write(sys, folder, &written)?;
    }
    set_status(api, &id, deployment.state).await?;
    Ok(id)
}

/// Sets the state of the deploy `id`: in `folder`, when this job wrote it,
/// and as a new status of its deployment.
pub(crate) async fn set_state(
    api: &Api<'_>,
    sys: &dyn Sys,
    id: &str,
    state: DeployState,
    folder: Option<&Path>,
) -> Result<(), ExtensionError> {
    if let Some(folder) = folder {
        record::set_state(sys, folder, id, state)?;
    }
    set_status(api, id, state).await
}

/// Adds a status with `state` to the deployment `id`, for people to see.
async fn set_status(api: &Api<'_>, id: &str, state: DeployState) -> Result<(), ExtensionError> {
    let body = json!({ "state": status_of(state) });
    let _status: Value = api
        .post(
            &api.repository(&format!("/deployments/{id}/statuses")),
            &body,
        )
        .await?;
    Ok(())
}

/// The status of GitHub for `state`.
const fn status_of(state: DeployState) -> &'static str {
    match state {
        DeployState::Waiting => "queued",
        DeployState::Running => "in_progress",
        DeployState::Succeeded => "success",
        DeployState::Failed => "failure",
    }
}
