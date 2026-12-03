//! Branches, files on branches, and dispatching the release workflow.

use base64::engine::general_purpose::STANDARD;
use serde_json::json;
use urepo_core::check::Unanswered;
use urepo_core::model::Commit;
use urepo_core::release::{ReleaseError, ReleaseInputs};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Branch, Content, Repository};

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

/// The text of `path` on `branch`, or `None` when the branch has no such file.
pub(crate) async fn file_text(
    api: &Api<'_>,
    branch: &str,
    path: &str,
) -> Result<Option<String>, Unanswered> {
    use base64::Engine as _;

    let read = Call::new(
        Method::Get,
        api.repository(&format!(
            "/contents/{}",
            urepo_sys::percent_encode_path(path)
        )),
        "contents: read",
    )
    .query("ref", branch)
    .tolerating(404);
    let response = api.send(&read).await?;
    if response.status == 404 {
        return Ok(None);
    }
    let file: Content = api.decode(&read, &response)?;
    if file.encoding != "base64" {
        return Err(Unanswered::Failed {
            reason: format!("{path} came back encoded as {}, not base64", file.encoding),
        });
    }
    let joined: String = file.content.split_whitespace().collect();
    let bytes = STANDARD
        .decode(joined)
        .map_err(|error| Unanswered::Failed {
            reason: format!("{path} is not valid base64 ({error})"),
        })?;
    Ok(Some(String::from_utf8_lossy(&bytes).into_owned()))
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
