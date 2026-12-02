//! Repository metadata, accounts, teams, and GitHub App installations.

use std::collections::BTreeMap;

use serde::Deserialize;
use urepo_core::check::{
    Account, AccountKind, Installation, RepositoryAccess, RepositoryFacts, Unanswered,
};
use urepo_core::release::ReleaseError;
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::{Membership, Repository};

#[derive(Deserialize)]
struct User {
    login: String,
    #[serde(rename = "type")]
    kind: String,
}

#[derive(Deserialize)]
struct Installed {
    id: u64,
    app_slug: String,
    repository_selection: String,
    #[serde(default)]
    permissions: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct Listed {
    full_name: String,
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

/// The installation of the app `app` on the organization that owns the
/// repository. An installation on selected repositories needs one more
/// request, for the list of them.
pub(crate) async fn installation(
    api: &Api<'_>,
    app: &str,
) -> Result<Option<Installation>, Unanswered> {
    let list = Call::new(
        Method::Get,
        format!("/orgs/{}/installations", api.owner()),
        "organization_administration: read",
    )
    .query("per_page", "100");
    let installed: Vec<Installed> = api.pages_under(&list, "installations").await?;
    let Some(found) = installed
        .into_iter()
        .find(|installed| installed.app_slug.eq_ignore_ascii_case(app))
    else {
        return Ok(None);
    };
    let access = if found.repository_selection == "all" {
        RepositoryAccess::All
    } else {
        let list = Call::new(
            Method::Get,
            format!("/user/installations/{}/repositories", found.id),
            "a token of a user who can see the installation",
        )
        .query("per_page", "100");
        let repositories: Vec<Listed> = api.pages_under(&list, "repositories").await?;
        RepositoryAccess::Selected {
            includes_repository: repositories
                .iter()
                .any(|repository| repository.full_name.eq_ignore_ascii_case(api.full_name())),
        }
    };
    Ok(Some(Installation {
        access,
        permissions: found.permissions,
    }))
}
