//! The fields of GitHub's responses that urepo reads, as the REST
//! documentation names them, and parsers for GitHub's commit and timestamp
//! fields.

use serde::Deserialize;
use urepo_core::model::Commit;
use urepo_core::release::ReleaseError;
use urepo_sys::Timestamp;

#[derive(Deserialize)]
pub(crate) struct Deployment {
    pub(crate) id: u64,
    pub(crate) sha: String,
    pub(crate) environment: String,
    pub(crate) created_at: String,
}

#[derive(Deserialize)]
pub(crate) struct Status {
    pub(crate) id: u64,
    pub(crate) state: String,
    pub(crate) created_at: String,
}

#[derive(Deserialize)]
pub(crate) struct Created {
    pub(crate) id: u64,
}

#[derive(Deserialize)]
pub(crate) struct Numbered {
    pub(crate) number: u64,
}

#[derive(Deserialize)]
pub(crate) struct Account {
    pub(crate) login: String,
}

#[derive(Deserialize)]
pub(crate) struct Branch {
    pub(crate) commit: Object,
}

#[derive(Deserialize)]
pub(crate) struct Reference {
    pub(crate) object: Object,
}

#[derive(Deserialize)]
pub(crate) struct Object {
    pub(crate) sha: String,
}

#[derive(Deserialize)]
pub(crate) struct Pull {
    pub(crate) number: u64,
    pub(crate) user: Account,
    pub(crate) head: Object,
    pub(crate) merge_commit_sha: Option<String>,
    pub(crate) merged_at: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct Review {
    pub(crate) id: u64,
    pub(crate) user: Option<Account>,
    pub(crate) state: String,
    pub(crate) commit_id: Option<String>,
}

#[derive(Deserialize)]
pub(crate) struct CommitDetail {
    pub(crate) author: Option<Account>,
    pub(crate) commit: GitCommit,
}

#[derive(Deserialize)]
pub(crate) struct GitCommit {
    pub(crate) author: GitAuthor,
}

#[derive(Deserialize)]
pub(crate) struct GitAuthor {
    pub(crate) name: String,
}

#[derive(Deserialize)]
pub(crate) struct Membership {
    pub(crate) state: String,
}

#[derive(Deserialize)]
pub(crate) struct Content {
    #[serde(default)]
    pub(crate) sha: String,
    #[serde(default)]
    pub(crate) encoding: String,
    #[serde(default)]
    pub(crate) content: String,
}

#[derive(Deserialize)]
pub(crate) struct Repository {
    pub(crate) default_branch: String,
    pub(crate) owner: Option<Account>,
}

#[derive(Deserialize)]
pub(crate) struct Comment {
    pub(crate) id: u64,
    pub(crate) body: Option<String>,
}

/// A commit as GitHub spells it.
pub(crate) fn commit_of(sha: &str) -> Result<Commit, ReleaseError> {
    sha.parse().map_err(|_| ReleaseError::GitHub {
        reason: format!("GitHub gave `{sha}` where a commit was expected"),
        status: None,
    })
}

/// A time as GitHub spells it, RFC 3339.
pub(crate) fn timestamp(text: &str) -> Result<Timestamp, ReleaseError> {
    text.parse().map_err(|_| ReleaseError::GitHub {
        reason: format!("GitHub gave `{text}` where a time was expected"),
        status: None,
    })
}
