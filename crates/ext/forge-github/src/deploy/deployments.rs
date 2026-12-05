//! Deploys as GitHub deployments: the task `urepo:<project>`, the run of
//! the deploy job in the payload, and the newest status for people to see.
//! What urepo trusts of a deploy is in the artifact of that run, in
//! `record`.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

use serde::Deserialize;
use serde_json::{Value, json};
use urepo_api::{DeployRecord, DeployState, ExtensionError};
use urepo_sys::{Sys, percent_encode};

use super::record::{self, Run};
use crate::api::Api;

/// The deployments that one call reads, the most that GitHub gives.
const PAGE: usize = 100;

/// What the runs that ended left, by their id. A run that ended does not
/// change, so one command reads each one time.
pub(crate) type Runs = Mutex<BTreeMap<String, Run>>;

#[derive(Deserialize)]
struct Listed {
    id: u64,
    sha: String,
    #[serde(default)]
    payload: Value,
}

#[derive(Deserialize)]
struct Created {
    id: u64,
}

/// The task of the deployments of `project`.
fn task(project: &str) -> String {
    format!("urepo:{project}")
}

/// The run of this job, and the folder where it writes its deploys, in a
/// deploy job.
pub(crate) struct Own<'own> {
    pub(crate) run: &'own str,
    pub(crate) folder: &'own Path,
}

/// The deploys of `project` to `environment`, newest first by the id of
/// their deployments, as the runs of the deploy workflow of `main` left
/// them. It reads every page of the deployments.
///
/// Nothing of a deployment or its statuses counts but the run that it
/// names. A deployment that names no run of that workflow is left out: an
/// older urepo, another tool, or anyone with write access made it. A
/// deployment of such a run counts as the deploy that the run wrote for it,
/// and as nothing when the run wrote none, so a job that stopped blocks no
/// later deploy. When the run ended and its deploys expired, urepo cannot
/// know that deploy, nor what ran before it, so the list ends there. Leaving
/// a deploy out can only make a rule refuse more.
pub(crate) async fn list(
    api: &Api<'_>,
    sys: &dyn Sys,
    runs: &Runs,
    own: Option<Own<'_>>,
    project: &str,
    environment: &str,
) -> Result<Vec<DeployRecord>, ExtensionError> {
    let mut listed: Vec<Listed> = Vec::new();
    for page in 1.. {
        let found: Vec<Listed> = api
            .get(&format!(
                "{}?task={}&environment={}&per_page={PAGE}&page={page}",
                api.repository("/deployments"),
                percent_encode(&task(project)),
                percent_encode(environment),
            ))
            .await?;
        let last = found.len() < PAGE;
        listed.extend(found);
        if last {
            break;
        }
    }
    listed.sort_by_key(|deployment| std::cmp::Reverse(deployment.id));
    let mut read_now: BTreeMap<String, Run> = BTreeMap::new();
    let mut deploys = Vec::new();
    for deployment in listed {
        let Some(id) = deployment.payload.get("run_id").and_then(Value::as_str) else {
            continue;
        };
        let id = id.to_owned();
        let cached = runs.lock().expect("no reader panics").get(&id).cloned();
        let run = match cached.or_else(|| read_now.get(&id).cloned()) {
            Some(run) => run,
            None => {
                let folder = own
                    .as_ref()
                    .filter(|own| own.run == id)
                    .map(|own| own.folder);
                let run = record::run(api, sys, &id, folder).await?;
                if run.completed || !run.trusted {
                    runs.lock()
                        .expect("no reader panics")
                        .insert(id.clone(), run.clone());
                }
                read_now.insert(id.clone(), run.clone());
                run
            }
        };
        if !run.trusted {
            continue;
        }
        let key = deployment.id.to_string();
        if let Some(deploy) = run.deploys.get(&key) {
            let same = deploy.environment == environment
                && deploy.build.project == project
                && deploy.build.commit.as_str() == deployment.sha;
            if same {
                deploys.push(deploy.clone());
            }
            continue;
        }
        if run.completed && !run.readable {
            break;
        }
    }
    Ok(deploys)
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
