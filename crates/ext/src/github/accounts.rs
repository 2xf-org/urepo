//! Team membership.

use urepo_core::release::ReleaseError;
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::Membership;

/// Whether `account` is an active member of `team`, `organization/team`.
pub(crate) async fn is_member(
    api: &Api<'_>,
    team: &str,
    account: &str,
) -> Result<bool, ReleaseError> {
    let Some((organization, slug)) = team.split_once('/').filter(|(_, slug)| !slug.contains('/'))
    else {
        return Err(ReleaseError::GitHub {
            reason: format!("the team `{team}` is not written organization/team"),
            status: None,
        });
    };
    let read = Call::new(
        Method::Get,
        format!(
            "/orgs/{}/teams/{}/memberships/{}",
            urepo_sys::percent_encode(organization),
            urepo_sys::percent_encode(slug),
            urepo_sys::percent_encode(account)
        ),
        "members: read (organization)",
    )
    .tolerating(404);
    let response = api.send(&read).await?;
    if response.status == 404 {
        return Ok(false);
    }
    let membership: Membership = api.decode(&read, &response)?;
    Ok(membership.state == "active")
}
