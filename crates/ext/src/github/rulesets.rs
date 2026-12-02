//! Repository rulesets and classic branch protection on the default branch.

use futures::future;
use serde::Deserialize;
use urepo_core::check::{
    Enforcement, PullRequestRule, RefPatterns, Ruleset, RulesetOrigin, Unanswered,
};
use urepo_sys::Method;

use crate::github::api::{Api, Call};
use crate::github::wire::Account;

/// What the rules of a repository need from a token.
const PERMISSION: &str = "administration: read";

#[derive(Deserialize)]
struct Summary {
    id: u64,
    target: String,
}

#[derive(Deserialize)]
struct Detail {
    name: String,
    enforcement: String,
    #[serde(default)]
    bypass_actors: Vec<Bypass>,
    conditions: Option<Conditions>,
    #[serde(default)]
    rules: Vec<Rule>,
}

#[derive(Deserialize)]
struct Bypass {
    actor_id: Option<u64>,
    actor_type: String,
}

#[derive(Deserialize)]
struct Conditions {
    ref_name: Option<RefName>,
}

#[derive(Deserialize)]
struct RefName {
    #[serde(default)]
    include: Vec<String>,
    #[serde(default)]
    exclude: Vec<String>,
}

#[derive(Deserialize)]
struct Rule {
    #[serde(rename = "type")]
    kind: String,
    parameters: Option<Parameters>,
}

#[derive(Deserialize, Default)]
struct Parameters {
    #[serde(default)]
    required_approving_review_count: u32,
    #[serde(default)]
    require_code_owner_review: bool,
}

#[derive(Deserialize)]
struct Protection {
    required_pull_request_reviews: Option<Reviews>,
    enforce_admins: Option<Enabled>,
}

#[derive(Deserialize)]
struct Reviews {
    #[serde(default)]
    required_approving_review_count: u32,
    #[serde(default)]
    require_code_owner_reviews: bool,
    bypass_pull_request_allowances: Option<Allowances>,
}

#[derive(Deserialize, Default)]
struct Allowances {
    #[serde(default)]
    users: Vec<Account>,
    #[serde(default)]
    teams: Vec<Slug>,
    #[serde(default)]
    apps: Vec<Slug>,
}

#[derive(Deserialize)]
struct Slug {
    slug: String,
}

#[derive(Deserialize)]
struct Enabled {
    enabled: bool,
}

/// Every branch ruleset of the repository and of the organization above it,
/// and the classic protection of `branch` when it has one.
pub(crate) async fn rulesets(api: &Api<'_>, branch: &str) -> Result<Vec<Ruleset>, Unanswered> {
    let list = Call::new(Method::Get, api.repository("/rulesets"), PERMISSION)
        .query("includes_parents", "true")
        .query("per_page", "100");
    let summaries: Vec<Summary> = api.pages(&list).await?;
    let branch_rulesets = summaries
        .into_iter()
        .filter(|summary| summary.target == "branch");
    let details: Vec<Detail> = future::try_join_all(branch_rulesets.map(|summary| async move {
        let read = Call::new(
            Method::Get,
            api.repository(&format!("/rulesets/{}", summary.id)),
            PERMISSION,
        )
        .query("includes_parents", "true");
        api.json::<Detail>(&read).await
    }))
    .await?;
    let mut found: Vec<Ruleset> = details.into_iter().map(ruleset).collect();
    found.extend(protection(api, branch).await?);
    Ok(found)
}

fn ruleset(detail: Detail) -> Ruleset {
    let enforcement = match detail.enforcement.as_str() {
        "active" => Enforcement::Active,
        "evaluate" => Enforcement::Evaluate,
        _ => Enforcement::Disabled,
    };
    let refs = detail
        .conditions
        .and_then(|conditions| conditions.ref_name)
        .unwrap_or(RefName {
            include: Vec::new(),
            exclude: Vec::new(),
        });
    let pull_request = detail
        .rules
        .into_iter()
        .find(|rule| rule.kind == "pull_request")
        .map(|rule| {
            let parameters = rule.parameters.unwrap_or_default();
            PullRequestRule {
                approvals: parameters.required_approving_review_count,
                code_owners: parameters.require_code_owner_review,
            }
        });
    Ruleset {
        name: detail.name,
        origin: RulesetOrigin::Ruleset,
        enforcement,
        refs: Some(RefPatterns {
            include: refs.include,
            exclude: refs.exclude,
        }),
        exempt: detail
            .bypass_actors
            .into_iter()
            .map(|actor| match actor.actor_id {
                Some(id) => format!("{} {id}", actor.actor_type),
                None => actor.actor_type,
            })
            .collect(),
        pull_request,
    }
}

/// The classic protection of `branch`, which exempts administrators unless
/// it enforces itself on them, and whoever its allowances name.
async fn protection(api: &Api<'_>, branch: &str) -> Result<Option<Ruleset>, Unanswered> {
    let read = Call::new(
        Method::Get,
        api.repository(&format!(
            "/branches/{}/protection",
            urepo_sys::percent_encode_path(branch)
        )),
        PERMISSION,
    )
    .tolerating(404);
    let response = api.send(&read).await?;
    if response.status == 404 {
        return Ok(None);
    }
    let found: Protection = api.decode(&read, &response)?;
    let mut exempt = Vec::new();
    if !found.enforce_admins.is_some_and(|admins| admins.enabled) {
        exempt.push("administrators".to_owned());
    }
    let pull_request = found.required_pull_request_reviews.map(|reviews| {
        let allowances = reviews.bypass_pull_request_allowances.unwrap_or_default();
        exempt.extend(allowances.users.into_iter().map(|user| user.login));
        exempt.extend(
            allowances
                .teams
                .into_iter()
                .map(|team| format!("team {}", team.slug)),
        );
        exempt.extend(
            allowances
                .apps
                .into_iter()
                .map(|app| format!("app {}", app.slug)),
        );
        PullRequestRule {
            approvals: reviews.required_approving_review_count,
            code_owners: reviews.require_code_owner_reviews,
        }
    });
    Ok(Some(Ruleset {
        name: "branch protection".to_owned(),
        origin: RulesetOrigin::BranchProtection,
        enforcement: Enforcement::Active,
        refs: None,
        exempt,
        pull_request,
    }))
}
