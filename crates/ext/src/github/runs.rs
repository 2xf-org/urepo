//! Runs of the release workflow, which vouch for the release records they write.

use urepo_core::release::{ReleaseError, ReleaseRun};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Run};

/// The run `run`, or `None` when no run has that number or it is a run of
/// another workflow than the release workflow.
pub(crate) async fn release_run(
    api: &Api<'_>,
    run: u64,
) -> Result<Option<ReleaseRun>, ReleaseError> {
    let read = Call::new(
        Method::Get,
        api.repository(&format!("/actions/runs/{run}")),
        "actions: read",
    )
    .tolerating(404);
    let response = api.send(&read).await?;
    if response.status == 404 {
        return Ok(None);
    }
    let found: Run = api.decode(&read, &response)?;
    let workflow = format!(".github/workflows/{}", api.release_workflow());
    if found.path != workflow {
        return Ok(None);
    }
    let actor = found
        .triggering_actor
        .or(found.actor)
        .map(|account| account.login)
        .unwrap_or_default();
    Ok(Some(ReleaseRun {
        id: found.id,
        branch: found.head_branch.unwrap_or_default(),
        event: found.event,
        actor,
        name: found.display_title,
        created: wire::timestamp(&found.created_at)?,
        updated: wire::timestamp(&found.updated_at)?,
        completed: found.status.as_deref() == Some("completed"),
    }))
}
