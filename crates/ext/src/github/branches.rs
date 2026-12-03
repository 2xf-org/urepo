//! Branches and dispatching the release workflow.

use serde_json::json;
use urepo_core::model::Commit;
use urepo_core::release::{ReleaseError, ReleaseInputs};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Branch, Repository};

/// The head commit of `branch`.
pub(crate) async fn head(api: &Api<'_>, branch: &str) -> Result<Commit, ReleaseError> {
    let read = Call::new(
        Method::Get,
        api.repository(&format!(
            "/branches/{}",
            urepo_sys::percent_encode_path(branch)
        )),
        "contents: read",
    );
    let found: Branch = api.json(&read).await?;
    wire::commit_of(&found.commit.sha)
}

/// The branch the repository opens on, which a workflow dispatch runs on.
pub(crate) async fn default_branch(api: &Api<'_>) -> Result<String, ReleaseError> {
    let read = Call::new(Method::Get, api.repository(""), "metadata: read");
    let found: Repository = api.json(&read).await?;
    Ok(found.default_branch)
}

/// Dispatches the release workflow on the default branch with the inputs of
/// a request or an approval.
pub(crate) async fn dispatch_workflow(
    api: &Api<'_>,
    inputs: &ReleaseInputs,
) -> Result<(), ReleaseError> {
    let branch = default_branch(api).await?;
    let dispatch = Call::new(
        Method::Post,
        api.repository(&format!(
            "/actions/workflows/{}/dispatches",
            urepo_sys::percent_encode(api.release_workflow())
        )),
        "actions: write",
    )
    .body(json!({"ref": branch, "inputs": inputs.to_dispatch()}));
    api.send(&dispatch).await?;
    Ok(())
}
