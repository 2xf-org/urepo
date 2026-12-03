//! Repository metadata, accounts, and teams.

use serde::Deserialize;
use urepo_core::check::{Account, AccountKind, RepositoryFacts, Unanswered};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::Repository;

#[derive(Deserialize)]
struct User {
    login: String,
    #[serde(rename = "type")]
    kind: String,
}

/// Who owns the repository and which branch it opens on.
pub(crate) async fn repository(api: &Api<'_>) -> Result<RepositoryFacts, Unanswered> {
    let read = Call::new(Method::Get, api.repository(""), "metadata: read");
    let found: Repository = api.json(&read).await?;
    let owner = found
        .owner
        .map_or_else(|| api.owner().to_owned(), |owner| owner.login);
    Ok(RepositoryFacts {
        owner,
        default_branch: found.default_branch,
    })
}

/// The account `login`, or `None` when GitHub knows none.
pub(crate) async fn account(api: &Api<'_>, login: &str) -> Result<Option<Account>, Unanswered> {
    let read = Call::new(
        Method::Get,
        format!("/users/{}", urepo_sys::percent_encode(login)),
        "public profile",
    )
    .tolerating(404);
    let response = api.send(&read).await?;
    if response.status == 404 {
        return Ok(None);
    }
    let user: User = api.decode(&read, &response)?;
    let kind = match user.kind.as_str() {
        "Bot" => AccountKind::Bot,
        "Organization" => AccountKind::Organization,
        _ => AccountKind::User,
    };
    Ok(Some(Account {
        login: user.login,
        kind,
    }))
}

/// Whether `organization` has a team `team`. A team the token cannot see is
/// reported as absent, as GitHub answers 404 for both.
pub(crate) async fn team_exists(
    api: &Api<'_>,
    organization: &str,
    team: &str,
) -> Result<bool, Unanswered> {
    let read = Call::new(
        Method::Get,
        format!(
            "/orgs/{}/teams/{}",
            urepo_sys::percent_encode(organization),
            urepo_sys::percent_encode(team)
        ),
        "members: read (organization)",
    )
    .tolerating(404);
    let response = api.send(&read).await?;
    Ok(response.status != 404)
}
