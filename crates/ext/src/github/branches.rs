//! Branches, files on branches, and dispatching the release workflow.

use base64::engine::general_purpose::STANDARD;
use serde_json::json;
use urepo_core::check::Unanswered;
use urepo_core::model::{Commit, relative_path};
use urepo_core::release::{FileChange, ReleaseError, ReleaseInputs};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Branch, Content, Reference, Repository};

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

/// Creates `change.branch` at the head of `change.base` and commits the
/// new text of the file to it, in place of the file's text there.
pub(crate) async fn change_file(api: &Api<'_>, change: &FileChange) -> Result<(), ReleaseError> {
    use base64::Engine as _;

    let base = Call::new(
        Method::Get,
        api.repository(&format!(
            "/git/ref/heads/{}",
            urepo_sys::percent_encode_path(&change.base)
        )),
        "contents: read",
    );
    let start: Reference = api.json(&base).await?;
    let branch = Call::new(Method::Post, api.repository("/git/refs"), "contents: write")
        .body(json!({"ref": format!("refs/heads/{}", change.branch), "sha": start.object.sha}));
    api.send(&branch).await?;

    let path = relative_path::slashed(&change.path);
    let location = api.repository(&format!(
        "/contents/{}",
        urepo_sys::percent_encode_path(&path)
    ));
    let existing = Call::new(Method::Get, location.clone(), "contents: read")
        .query("ref", &change.branch)
        .tolerating(404);
    let response = api.send(&existing).await?;
    let mut body = json!({
        "message": change.title,
        "content": STANDARD.encode(&change.content),
        "branch": change.branch,
    });
    if response.status != 404 {
        let file: Content = api.decode(&existing, &response)?;
        body["sha"] = json!(file.sha);
    }
    let write = Call::new(Method::Put, location, "contents: write").body(body);
    api.send(&write).await?;
    Ok(())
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

/// Dispatches the release workflow on the default branch with the given
/// release request inputs.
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
