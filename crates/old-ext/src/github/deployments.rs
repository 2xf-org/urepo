//! GitHub deployments, which record the releases.

use serde_json::{Value, json};
use urepo_old_core::model::{Commit, EnvironmentName, ProjectName};
use urepo_old_core::release::{PastRelease, ReleaseError, ReleaseState};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Created, Deployment, Status};

/// The task of the deployments that record the releases of `project`:
/// `urepo:<project>`.
fn deployment_task(project: &ProjectName) -> String {
    format!("urepo:{project}")
}

/// The call that lists the deployments of `environment` that record the
/// releases of `project`, of `commit` alone when it is given, newest first.
fn list(
    api: &Api<'_>,
    environment: &EnvironmentName,
    project: &ProjectName,
    commit: Option<&Commit>,
) -> Call {
    let list = Call::new(
        Method::Get,
        api.repository("/deployments"),
        "deployments: read",
    );
    let list = match commit {
        Some(commit) => list.query("sha", commit.as_str()),
        None => list,
    };
    list.query("environment", environment.as_str())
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
    let list = list(api, environment, project, None);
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

/// Every deployment of `project` in `environment`, of `commit` alone when it
/// is given, newest first, with the state of its newest status and the run
/// its payload names.
pub(crate) async fn releases(
    api: &Api<'_>,
    environment: &EnvironmentName,
    project: &ProjectName,
    commit: Option<&Commit>,
) -> Result<Vec<PastRelease>, ReleaseError> {
    let deployments: Vec<Deployment> = api.pages(&list(api, environment, project, commit)).await?;
    let mut releases = Vec::with_capacity(deployments.len());
    for deployment in deployments {
        let state = match newest_state(api, deployment.id).await?.as_deref() {
            Some("success") => Some(ReleaseState::Success),
            Some("failure") => Some(ReleaseState::Failure),
            _ => None,
        };
        releases.push(PastRelease {
            id: deployment.id,
            commit: wire::commit_of(&deployment.sha)?,
            created: wire::timestamp(&deployment.created_at)?,
            state,
            request: deployment.payload.get("request").and_then(Value::as_u64),
        });
    }
    releases.sort_by(|left, right| right.id.cmp(&left.id));
    Ok(releases)
}

/// Writes a deployment of `commit` of `project` in `environment`, whose
/// payload names the run of `request`, and its status `state`.
/// `auto_inactive` is off: GitHub would otherwise mark the deployments of
/// every other project in the environment *inactive*.
pub(crate) async fn record(
    api: &Api<'_>,
    environment: &EnvironmentName,
    project: &ProjectName,
    commit: &Commit,
    request: Option<u64>,
    state: ReleaseState,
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
        "payload": {"request": request},
        "description": format!("urepo release of {project}"),
    }));
    let created: Created = api.json(&create).await?;
    let status = Call::new(
        Method::Post,
        api.repository(&format!("/deployments/{}/statuses", created.id)),
        "deployments: write",
    )
    .body(json!({"state": state.as_str(), "auto_inactive": false}));
    api.send(&status).await?;
    Ok(())
}
