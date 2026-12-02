//! Pull requests: the pull request that merged a commit, its reviews, and
//! opening release pull requests.

use std::collections::BTreeMap;

use serde_json::json;
use urepo_core::model::Commit;
use urepo_core::release::{Approval, FileChange, PullRequest, ReleaseError};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::branches;
use crate::github::wire::{self, CommitDetail, Numbered, Pull, Review};

/// The pull request that was merged as `merged`, with its author, its
/// final commit and that commit's author, and the reviews whose latest
/// state is an approval. `None` when no merged pull request has the commit.
pub(crate) async fn merged_as(
    api: &Api<'_>,
    merged: &Commit,
) -> Result<Option<PullRequest>, ReleaseError> {
    let list = Call::new(
        Method::Get,
        api.repository(&format!("/commits/{merged}/pulls")),
        "pull_requests: read",
    )
    .query("per_page", "100");
    let pulls: Vec<Pull> = api.pages(&list).await?;
    let Some(pull) = pulls.iter().find(|pull| {
        pull.merged_at.is_some() && pull.merge_commit_sha.as_deref() == Some(merged.as_str())
    }) else {
        return Ok(None);
    };
    let head = wire::commit_of(&pull.head.sha)?;
    let detail = Call::new(
        Method::Get,
        api.repository(&format!("/commits/{head}")),
        "contents: read",
    );
    let detail: CommitDetail = api.json(&detail).await?;
    let head_author = detail
        .author
        .map_or(detail.commit.author.name, |account| account.login);
    let reviews = Call::new(
        Method::Get,
        api.repository(&format!("/pulls/{}/reviews", pull.number)),
        "pull_requests: read",
    )
    .query("per_page", "100");
    let reviews: Vec<Review> = api.pages(&reviews).await?;
    Ok(Some(PullRequest {
        number: pull.number,
        author: pull.user.login.clone(),
        head,
        head_author,
        approvals: approvals(reviews)?,
    }))
}

/// The reviews whose reviewer's latest decisive review is an approval. A
/// comment changes nothing, a request for changes or a dismissal withdraws.
fn approvals(mut reviews: Vec<Review>) -> Result<Vec<Approval>, ReleaseError> {
    reviews.sort_by_key(|review| review.id);
    let mut latest: BTreeMap<String, Review> = BTreeMap::new();
    for review in reviews {
        let decisive = matches!(
            review.state.as_str(),
            "APPROVED" | "CHANGES_REQUESTED" | "DISMISSED"
        );
        if let (true, Some(account)) = (decisive, &review.user) {
            latest.insert(account.login.clone(), review);
        }
    }
    latest
        .into_iter()
        .filter(|(_, review)| review.state == "APPROVED")
        .map(|(reviewer, review)| {
            let commit = review
                .commit_id
                .as_deref()
                .ok_or_else(|| ReleaseError::GitHub {
                    reason: format!("the approving review of {reviewer} names no commit"),
                    status: None,
                })?;
            Ok(Approval {
                reviewer,
                commit: wire::commit_of(commit)?,
            })
        })
        .collect()
}

/// Changes one file on a new branch and opens a pull request from it.
pub(crate) async fn open(api: &Api<'_>, change: &FileChange) -> Result<u64, ReleaseError> {
    branches::change_file(api, change).await?;
    let open = Call::new(
        Method::Post,
        api.repository("/pulls"),
        "pull_requests: write",
    )
    .body(json!({
        "title": change.title,
        "head": change.branch,
        "base": change.base,
        "body": change.body,
    }));
    let opened: Numbered = api.json(&open).await?;
    Ok(opened.number)
}
