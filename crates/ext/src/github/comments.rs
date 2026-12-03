//! The pull request comment maintained by `urepo ci result`: one comment found by
//! a hidden marker and updated on every subsequent run.

use serde_json::json;
use urepo_core::release::ReleaseError;
use urepo_sys::Method;

use crate::github::api::{Api, ApiError, Call};
use crate::github::wire::Comment;

/// The line that marks the comment of `marker` and stays out of sight.
fn marker_line(marker: &str) -> String {
    format!("<!-- urepo:{marker} -->")
}

/// Writes `body` as the one comment of `pull_request` that carries `marker`:
/// it edits the latest comment with the marker, or adds one when there is
/// none or the token may not edit it, as when a person's token wrote it.
pub(crate) async fn keep(
    api: &Api<'_>,
    pull_request: u64,
    marker: &str,
    body: &str,
) -> Result<(), ReleaseError> {
    let valid = !marker.is_empty()
        && marker
            .chars()
            .all(|character| character.is_ascii_alphanumeric() || character == '-');
    if !valid {
        return Err(ReleaseError::GitHub {
            reason: format!("the comment marker `{marker}` is not letters, digits and hyphens"),
            status: None,
        });
    }
    let line = marker_line(marker);
    let text = format!("{line}\n{body}");
    let list = Call::new(
        Method::Get,
        api.repository(&format!("/issues/{pull_request}/comments")),
        "pull_requests: read",
    )
    .query("per_page", "100");
    let existing: Vec<Comment> = api.pages(&list).await?;
    let found = existing.iter().rev().find(|comment| {
        comment
            .body
            .as_deref()
            .is_some_and(|text| text.contains(&line))
    });
    if let Some(found) = found {
        let edit = Call::new(
            Method::Patch,
            api.repository(&format!("/issues/comments/{}", found.id)),
            "pull_requests: write",
        )
        .body(json!({"body": text}));
        match api.send(&edit).await {
            Ok(_) => return Ok(()),
            Err(ApiError::Forbidden { .. } | ApiError::Http { status: 404, .. }) => {}
            Err(error) => return Err(error.into()),
        }
    }
    let add = Call::new(
        Method::Post,
        api.repository(&format!("/issues/{pull_request}/comments")),
        "pull_requests: write",
    )
    .body(json!({"body": text}));
    let _: Comment = api.json(&add).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_marker_is_an_html_comment() {
        assert_eq!(marker_line("ci-result"), "<!-- urepo:ci-result -->");
    }
}
