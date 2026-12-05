//! Deploys as GitHub deployments: the task `urepo:<project>`, the build in
//! the payload, and the state as the newest status.

use serde::Deserialize;
use serde_json::{Value, json};
use urepo_api::{DeployState, Deployment, ExtensionError};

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

/// The deploys of `project` to `environment`, newest first.
///
/// A deployment whose payload has no `build` is the deploy of another tool
/// with the same task, such as an older urepo, and is left out. Leaving one
/// out can only make a rule refuse more.
pub(crate) async fn list(
    api: &Api<'_>,
    project: &str,
    environment: &str,
) -> Result<Vec<Deployment>, ExtensionError> {
    let listed: Vec<Listed> = api
        .get(&format!(
            "{}?task={}&environment={environment}&per_page=100",
            api.repository("/deployments"),
            task(project)
        ))
        .await?;
    let mut deployments = Vec::with_capacity(listed.len());
    for deployment in listed {
        if deployment.payload.get("build").is_none() {
            continue;
        }
        let statuses: Vec<Status> = api
            .get(&format!(
                "{}?per_page=1",
                api.repository(&format!("/deployments/{}/statuses", deployment.id))
            ))
            .await?;
        let state = statuses
            .first()
            .map_or(DeployState::Waiting, |status| state_of(&status.state));
        let commit = deployment.sha.parse().map_err(|_| {
            ExtensionError::new(format!(
                "GitHub gave {} where a commit was expected",
                deployment.sha
            ))
        })?;
        let malformed = || {
            ExtensionError::new(format!(
                "the GitHub deployment {} of {project} to {environment} names no build, so urepo trusts no deploy of it\n  fix: remove that deployment on GitHub",
                deployment.id
            ))
        };
        let build = deployment
            .payload
            .get("build")
            .and_then(Value::as_str)
            .filter(|build| !build.is_empty())
            .ok_or_else(malformed)?;
        let keep = deployment
            .payload
            .get("keep")
            .and_then(Value::as_array)
            .filter(|keep| !keep.is_empty())
            .ok_or_else(malformed)?
            .iter()
            .map(|kept| kept.as_str().map(str::to_owned).ok_or_else(malformed))
            .collect::<Result<Vec<String>, ExtensionError>>()?;
        deployments.push(Deployment {
            project: project.to_owned(),
            environment: environment.to_owned(),
            commit,
            build: build.to_owned(),
            keep,
            state,
        });
    }
    Ok(deployments)
}

/// Creates a deployment for `deployment`, with its state as the first
/// status, and returns its id.
pub(crate) async fn add(api: &Api<'_>, deployment: &Deployment) -> Result<String, ExtensionError> {
    let body = json!({
        "ref": deployment.commit.as_str(),
        "task": task(&deployment.project),
        "environment": deployment.environment,
        "payload": {"build": deployment.build, "keep": deployment.keep},
        "description": format!("urepo deploys {}", deployment.project),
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
