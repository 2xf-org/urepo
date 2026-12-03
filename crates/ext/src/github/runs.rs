//! Runs of the release workflow: the requests, and dispatching one.

use serde_json::json;
use urepo_core::model::ReleaseAddress;
use urepo_core::release::{ReleaseError, ReleaseInputs, Request};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::Run;

/// The workflow file of the release workflow, which `urepo config init`
/// writes.
const RELEASE_WORKFLOW: &str = "release.yml";

/// The newest request for `address`: of the runs of the release workflow a
/// `workflow_dispatch` started on `branch`, newest first, the first that
/// succeeded or is still running and whose name asks for `address`. It reads
/// one page after another and stops at the first match.
pub(crate) async fn newest_request(
    api: &Api<'_>,
    address: &ReleaseAddress,
    branch: &str,
) -> Result<Option<Request>, ReleaseError> {
    let list = Call::new(
        Method::Get,
        api.repository(&format!("/actions/workflows/{RELEASE_WORKFLOW}/runs")),
        "actions: read",
    )
    .query("event", "workflow_dispatch")
    .query("branch", branch)
    .query("per_page", "100");
    let mut pages = api.paged(&list, Some("workflow_runs"));
    while let Some(runs) = pages.next::<Run>().await? {
        for run in runs {
            let counts = run.status.as_deref() != Some("completed")
                || run.conclusion.as_deref() == Some("success");
            if !counts {
                continue;
            }
            let Some(inputs) = ReleaseInputs::from_run_name(&run.display_title) else {
                continue;
            };
            if inputs.address != *address {
                continue;
            }
            let actor = run
                .triggering_actor
                .or(run.actor)
                .map(|account| account.login)
                .unwrap_or_default();
            return Ok(Some(Request {
                inputs,
                actor,
                run: run.id,
            }));
        }
    }
    Ok(None)
}

/// Dispatches the release workflow on `branch` with `inputs`.
pub(crate) async fn dispatch(
    api: &Api<'_>,
    branch: &str,
    inputs: &ReleaseInputs,
) -> Result<(), ReleaseError> {
    let dispatch = Call::new(
        Method::Post,
        api.repository(&format!("/actions/workflows/{RELEASE_WORKFLOW}/dispatches")),
        "actions: write",
    )
    .body(json!({"ref": branch, "inputs": inputs.to_dispatch()}));
    api.send(&dispatch).await?;
    Ok(())
}
