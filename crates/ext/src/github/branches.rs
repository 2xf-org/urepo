//! Branches and files on branches.

use base64::engine::general_purpose::STANDARD;
use urepo_core::check::Unanswered;
use urepo_core::model::Commit;
use urepo_core::release::ReleaseError;
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Branch, Content};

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
