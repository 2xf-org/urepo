//! Deploys as GitHub deployments: the task `urepo:<project>`, the build in
//! the payload, and the state as the newest status.

use futures::future;
use serde::Deserialize;
use serde_json::{Value, json};
use urepo_api::{Build, DeployRecord, DeployState, ExtensionError};

use crate::api::Api;

#[derive(Deserialize)]
struct Listed {
    id: u64,
    sha: String,
    #[serde(default)]
    payload: Value,
}

#[derive(Deserialize)]
struct Status {
    state: String,
}

#[derive(Deserialize)]
struct Created {
    id: u64,
}

/// The task of the deployments of `project`.
fn task(project: &str) -> String {
    format!("urepo:{project}")
}

/// The deploys of `project` to `environment`, newest first. The statuses of
/// the deployments are read together.
///
/// A deployment whose payload has no `build` is the deploy of another tool
/// with the same task, such as an older urepo, and is left out. Leaving one
/// out can only make a rule refuse more.
pub(crate) async fn list(
    api: &Api<'_>,
    project: &str,
    environment: &str,
) -> Result<Vec<DeployRecord>, ExtensionError> {
    let listed: Vec<Listed> = api
        .get(&format!(
            "{}?task={}&environment={environment}&per_page=100",
            api.repository("/deployments"),
            task(project)
        ))
        .await?;
    let ours: Vec<Listed> = listed
        .into_iter()
        .filter(|deployment| deployment.payload.get("build").is_some())
        .collect();
    let states = future::try_join_all(ours.iter().map(|deployment| async move {
        let statuses: Vec<Status> = api
            .get(&format!(
                "{}?per_page=1",
                api.repository(&format!("/deployments/{}/statuses", deployment.id))
            ))
            .await?;
        Ok::<DeployState, ExtensionError>(
            statuses
                .first()
                .map_or(DeployState::Waiting, |status| state_of(&status.state)),
        )
    }))
    .await?;
    ours.into_iter()
        .zip(states)
        .map(|(deployment, state)| read(project, environment, deployment, state))
        .collect()
}

/// The deploy that `deployment` records, or why urepo does not trust it.
fn read(
    project: &str,
    environment: &str,
    deployment: Listed,
    state: DeployState,
) -> Result<DeployRecord, ExtensionError> {
    let malformed = || {
        ExtensionError::new(format!(
            "the GitHub deployment {} of {project} to {environment} names no build, so urepo trusts no deploy of it\n  fix: remove that deployment on GitHub",
            deployment.id
        ))
    };
    let commit = deployment.sha.parse().map_err(|_| {
        ExtensionError::new(format!(
            "GitHub gave {} where a commit was expected\n  fix: remove that deployment on GitHub",
            deployment.sha
        ))
    })?;
    let payload = &deployment.payload;
    let digest = payload
        .get("build")
        .and_then(Value::as_str)
        .filter(|build| !build.is_empty())
        .ok_or_else(malformed)?;
    let image = match payload.get("image") {
        None | Some(Value::Null) => None,
        Some(image) => Some(image.as_str().ok_or_else(malformed)?.to_owned()),
    };
    let keep = payload
        .get("keep")
        .and_then(Value::as_array)
        .filter(|keep| !keep.is_empty() || image.is_some())
        .ok_or_else(malformed)?
        .iter()
        .map(|kept| kept.as_str().map(str::to_owned).ok_or_else(malformed))
        .collect::<Result<Vec<String>, ExtensionError>>()?;
    Ok(DeployRecord {
        id: deployment.id.to_string(),
        environment: environment.to_owned(),
        build: Build {
            project: project.to_owned(),
            commit,
            digest: digest.to_owned(),
            keep,
            image,
        },
        state,
        by: payload.get("by").and_then(Value::as_str).map(str::to_owned),
        force: payload
            .get("force")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

/// Creates a GitHub deployment of `deployment`, with its state as its first
/// status, and returns its id. In a job, the payload names the run of the
/// job, `GITHUB_RUN_ID`, so the job `finish` of that run can end a deploy
/// that the job left running.
pub(crate) async fn add(
    api: &Api<'_>,
    deployment: &DeployRecord,
    run: Option<String>,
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
    set_state(api, &id, deployment.state).await?;
    Ok(id)
}

/// Adds a status with `state` to the deployment `id`.
pub(crate) async fn set_state(
    api: &Api<'_>,
    id: &str,
    state: DeployState,
) -> Result<(), ExtensionError> {
    let body = json!({ "state": status_of(state) });
    let _status: Value = api
        .post(
            &api.repository(&format!("/deployments/{id}/statuses")),
            &body,
        )
        .await?;
    Ok(())
}

/// The state of a status of GitHub. GitHub makes a deployment that an
/// environment ran `inactive` when a newer one succeeds, so it ran too.
fn state_of(status: &str) -> DeployState {
    match status {
        "success" | "inactive" => DeployState::Succeeded,
        "failure" | "error" => DeployState::Failed,
        "in_progress" => DeployState::Running,
        _ => DeployState::Waiting,
    }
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
