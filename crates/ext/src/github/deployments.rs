//! GitHub deployments, which record the releases, and deployment
//! environments.

use serde::Deserialize;
use serde_json::{Value, json};
use urepo_core::check::{DeploymentEnvironment, Unanswered};
use urepo_core::model::{Commit, EnvironmentName, ProjectName};
use urepo_core::release::{PastRelease, ReleaseError, deployment_task};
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

/// The call that lists the deployments of `environment` that record the
/// releases of `project`, newest first.
fn list(api: &Api<'_>, environment: &EnvironmentName, project: &ProjectName) -> Call {
    Call::new(
        Method::Get,
        api.repository("/deployments"),
        "deployments: read",
    )
    .query("environment", environment.as_str())
    .query("task", deployment_task(project))
    .query("per_page", "100")
}

/// The commit of the newest deployment of `project` in `environment` whose
/// newest status is *success*. It reads one page after another and stops
/// at the first, typically on the first page.
pub(crate) async fn live_commit(
    api: &Api<'_>,
    environment: &EnvironmentName,
    project: &ProjectName,
) -> Result<Option<Commit>, ReleaseError> {
    let list = list(api, environment, project);
    let mut pages = api.paged(&list, None);
    while let Some(deployments) = pages.next::<Deployment>().await? {
        for deployment in deployments {
            if newest_state(api, deployment.id).await?.as_deref() == Some("success") {
                return Ok(Some(wire::commit_of(&deployment.sha)?));
            }
        }
    }
    Ok(None)
}

/// The state of the newest status of the deployment `id`, or `None` when it
/// has none.
async fn newest_state(api: &Api<'_>, id: u64) -> Result<Option<String>, ReleaseError> {
    let list = Call::new(
        Method::Get,
        api.repository(&format!("/deployments/{id}/statuses")),
        "deployments: read",
    )
    .query("per_page", "100");
    let mut pages = api.paged(&list, None);
    let statuses: Vec<Status> = pages.next().await?.unwrap_or_default();
    Ok(statuses
        .into_iter()
        .max_by_key(|status| status.id)
        .map(|status| status.state))
}

/// Every deployment of `project` in `environment`, newest first.
pub(crate) async fn releases(
    api: &Api<'_>,
    environment: &EnvironmentName,
    project: &ProjectName,
) -> Result<Vec<PastRelease>, ReleaseError> {
    let deployments: Vec<Deployment> = api.pages(&list(api, environment, project)).await?;
    let mut releases = deployments
        .into_iter()
        .map(|deployment| {
            Ok(PastRelease {
                id: deployment.id,
                commit: wire::commit_of(&deployment.sha)?,
                created: wire::timestamp(&deployment.created_at)?,
            })
        })
        .collect::<Result<Vec<_>, ReleaseError>>()?;
    releases.sort_by(|left, right| right.id.cmp(&left.id));
    Ok(releases)
}

/// Writes a deployment of `commit` of `project` in `environment` and its
/// status *success*. `auto_inactive` is off: GitHub would otherwise mark the
/// deployments of every other project in the environment *inactive*.
pub(crate) async fn record(
    api: &Api<'_>,
    environment: &EnvironmentName,
    project: &ProjectName,
    commit: &Commit,
) -> Result<(), ReleaseError> {
    let create = Call::new(
        Method::Post,
        api.repository("/deployments"),
        "deployments: write",
    )
    .body(json!({
        "ref": commit.as_str(),
        "environment": environment.as_str(),
        "task": deployment_task(project),
        "auto_merge": false,
        "required_contexts": [],
        "description": format!("urepo release of {project}"),
    }));
    let created: Created = api.json(&create).await?;
    let status = Call::new(
        Method::Post,
        api.repository(&format!("/deployments/{}/statuses", created.id)),
        "deployments: write",
    )
    .body(json!({"state": "success", "auto_inactive": false}));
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
