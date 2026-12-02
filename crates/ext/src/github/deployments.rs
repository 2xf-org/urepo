//! GitHub deployment records and deployment environments.

use std::cmp::Reverse;

use futures::future;
use serde::Deserialize;
use serde_json::{Value, json};
use urepo_core::check::{DeploymentEnvironment, Unanswered};
use urepo_core::model::Commit;
use urepo_core::release::{DeploymentId, DeploymentRecord, DeploymentState, ReleaseError};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Created, Deployment, Status};

#[derive(Deserialize)]
struct Environment {
    name: String,
    #[serde(default)]
    protection_rules: Vec<ProtectionRule>,
    deployment_branch_policy: Option<Value>,
}

#[derive(Deserialize)]
struct ProtectionRule {
    #[serde(rename = "type")]
    kind: String,
}

/// Every deployment record of `environment`, with the state and the time of
/// its latest status.
pub(crate) async fn records(
    api: &Api<'_>,
    environment: &str,
) -> Result<Vec<DeploymentRecord>, ReleaseError> {
    let list = Call::new(
        Method::Get,
        api.repository("/deployments"),
        "deployments: read",
    )
    .query("environment", environment)
    .query("per_page", "100");
    let deployments: Vec<Deployment> = api.pages(&list).await?;
    future::try_join_all(deployments.iter().map(|deployment| record(api, deployment))).await
}

async fn record(api: &Api<'_>, deployment: &Deployment) -> Result<DeploymentRecord, ReleaseError> {
    let list = Call::new(
        Method::Get,
        api.repository(&format!("/deployments/{}/statuses", deployment.id)),
        "deployments: read",
    )
    .query("per_page", "100");
    let mut statuses: Vec<Status> = api.pages(&list).await?;
    statuses.sort_by_key(|status| Reverse(status.id));
    let latest = statuses.iter().find(|status| status.state != "inactive");
    let (state, set_at) = match latest {
        Some(status) => (state_of(&status.state)?, &status.created_at),
        None => (DeploymentState::InProgress, &deployment.created_at),
    };
    Ok(DeploymentRecord {
        id: DeploymentId(deployment.id),
        environment: deployment.environment.clone(),
        commit: wire::commit_of(&deployment.sha)?,
        state,
        updated: wire::timestamp(set_at)?,
    })
}

/// Creates the deployment record and its first status, *in progress*.
pub(crate) async fn create(
    api: &Api<'_>,
    environment: &str,
    commit: &Commit,
) -> Result<DeploymentId, ReleaseError> {
    let create = Call::new(
        Method::Post,
        api.repository("/deployments"),
        "deployments: write",
    )
    .body(json!({
        "ref": commit.as_str(),
        "environment": environment,
        "auto_merge": false,
        "required_contexts": [],
        "description": "urepo release",
    }));
    let created: Created = api.json(&create).await?;
    let id = DeploymentId(created.id);
    set_state(api, id, DeploymentState::InProgress).await?;
    Ok(id)
}

/// Sets a status on a record. `auto_inactive` is off: GitHub would
/// otherwise mark the earlier successes of the environment *inactive*,
/// which would hide them if this one fails.
pub(crate) async fn set_state(
    api: &Api<'_>,
    record: DeploymentId,
    state: DeploymentState,
) -> Result<(), ReleaseError> {
    let name = match state {
        DeploymentState::InProgress => "in_progress",
        DeploymentState::Success => "success",
        DeploymentState::Failure => "failure",
    };
    let status = Call::new(
        Method::Post,
        api.repository(&format!("/deployments/{record}/statuses")),
        "deployments: write",
    )
    .body(json!({"state": name, "auto_inactive": false}));
    api.send(&status).await?;
    Ok(())
}

/// Every deployment environment of the repository.
pub(crate) async fn environments(api: &Api<'_>) -> Result<Vec<DeploymentEnvironment>, Unanswered> {
    let list = Call::new(
        Method::Get,
        api.repository("/environments"),
        "administration: read",
    )
    .query("per_page", "100");
    let found: Vec<Environment> = api.pages_under(&list, "environments").await?;
    Ok(found
        .into_iter()
        .map(|environment| DeploymentEnvironment {
            name: environment.name,
            branch_policy: environment
                .deployment_branch_policy
                .is_some_and(|policy| !policy.is_null()),
            reviewers: environment
                .protection_rules
                .iter()
                .any(|rule| rule.kind == "required_reviewers"),
        })
        .collect())
}

fn state_of(state: &str) -> Result<DeploymentState, ReleaseError> {
    match state {
        "success" => Ok(DeploymentState::Success),
        "failure" | "error" => Ok(DeploymentState::Failure),
        "in_progress" | "queued" | "pending" => Ok(DeploymentState::InProgress),
        other => Err(ReleaseError::GitHub {
            reason: format!(
                "a deployment status has the state `{other}`, which GitHub does not document"
            ),
            status: None,
        }),
    }
}
