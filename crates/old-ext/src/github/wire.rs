//! The fields of GitHub's responses that urepo reads, as the REST
//! documentation names them, and parsers for GitHub's commit and timestamp
//! fields.

use serde::Deserialize;
use serde_json::Value;
use urepo_old_core::model::Commit;
use urepo_old_core::release::ReleaseError;
use urepo_sys::Timestamp;

#[derive(Deserialize)]
pub(crate) struct Deployment {
    pub(crate) id: u64,
    pub(crate) sha: String,
    pub(crate) created_at: String,
    #[serde(default)]
    pub(crate) payload: Value,
}

#[derive(Deserialize)]
pub(crate) struct Run {
    pub(crate) id: u64,
    pub(crate) display_title: String,
    pub(crate) created_at: String,
    pub(crate) head_sha: String,
    pub(crate) actor: Option<Account>,
    pub(crate) triggering_actor: Option<Account>,
}

#[derive(Deserialize)]
pub(crate) struct Status {
    pub(crate) id: u64,
    pub(crate) state: String,
}

#[derive(Deserialize)]
pub(crate) struct Created {
    pub(crate) id: u64,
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
pub(crate) struct Object {
    pub(crate) sha: String,
}

/// A commit as GitHub spells it.
pub(crate) fn commit_of(sha: &str) -> Result<Commit, ReleaseError> {
    sha.parse().map_err(|_| ReleaseError::Forge {
        reason: format!("github: GitHub gave `{sha}` where a commit was expected"),
        status: None,
    })
}

/// A time as GitHub spells it, RFC 3339.
pub(crate) fn timestamp(text: &str) -> Result<Timestamp, ReleaseError> {
    text.parse().map_err(|_| ReleaseError::Forge {
        reason: format!("github: GitHub gave `{text}` where a time was expected"),
        status: None,
    })
}
