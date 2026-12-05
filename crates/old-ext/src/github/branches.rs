//! Branches.

use urepo_old_core::model::Commit;
use urepo_old_core::release::ReleaseError;
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{self, Branch};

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
