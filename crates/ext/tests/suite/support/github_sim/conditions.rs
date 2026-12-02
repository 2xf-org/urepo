//! What a simulated GitHub holds for the conditions of §9: accounts, teams,
//! rulesets, branch protection, deployment environments and app
//! installations, and the read-only endpoints that report them.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};
use urepo_sys::Response;

use super::service::{self, GitHub, Target};

/// A ruleset of a repository or of its organization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubRuleset {
    name: String,
    target: String,
    enforcement: String,
    source_type: String,
    include: Vec<String>,
    exclude: Vec<String>,
    bypass: Vec<(String, Option<u64>)>,
    pull_request: Option<(u32, bool)>,
}

impl GitHubRuleset {
    /// An active ruleset named `name` for branches, which covers no branch
    /// yet and requires nothing.
    #[must_use]
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            target: "branch".to_owned(),
            enforcement: "active".to_owned(),
            source_type: "Repository".to_owned(),
            include: Vec::new(),
            exclude: Vec::new(),
            bypass: Vec::new(),
            pull_request: None,
        }
    }

    /// Covers the branches that match `pattern`: `~DEFAULT_BRANCH`, `~ALL`,
    /// or `refs/heads/...`.
    #[must_use]
    pub(crate) fn including(mut self, pattern: impl Into<String>) -> Self {
        self.include.push(pattern.into());
        self
    }

    /// Leaves out the branches that match `pattern`.
    #[must_use]
    pub(crate) fn excluding(mut self, pattern: impl Into<String>) -> Self {
        self.exclude.push(pattern.into());
        self
    }

    /// Sets how it is enforced: `active`, `evaluate` or `disabled`.
    #[must_use]
    pub(crate) fn enforced_as(mut self, enforcement: impl Into<String>) -> Self {
        self.enforcement = enforcement.into();
        self
    }

    /// Makes it a ruleset of the organization, not of the repository.
    #[must_use]
    pub(crate) fn of_the_organization(mut self) -> Self {
        self.source_type = "Organization".to_owned();
        self
    }

    /// Lets an actor bypass it, such as `RepositoryRole` with the id 5 for
    /// administrators.
    #[must_use]
    pub(crate) fn bypassed_by(
        mut self,
        actor_type: impl Into<String>,
        actor_id: Option<u64>,
    ) -> Self {
        self.bypass.push((actor_type.into(), actor_id));
        self
    }

    /// Requires a pull request with `approvals` approving reviews, and with
    /// `code_owners` a review by the code owners.
    #[must_use]
    pub(crate) const fn requiring_pull_request(
        mut self,
        approvals: u32,
        code_owners: bool,
    ) -> Self {
        self.pull_request = Some((approvals, code_owners));
        self
    }

    fn summary(&self, id: u64) -> Value {
        json!({"id": id, "name": self.name, "target": self.target,
               "source_type": self.source_type, "enforcement": self.enforcement})
    }

    fn detail(&self, id: u64) -> Value {
        let rules: Vec<Value> = self
            .pull_request
            .iter()
            .map(|(approvals, code_owners)| {
                json!({"type": "pull_request", "parameters": {
                    "required_approving_review_count": approvals,
                    "require_code_owner_review": code_owners}})
            })
            .collect();
        let bypass: Vec<Value> = self
            .bypass
            .iter()
            .map(|(actor_type, actor_id)| {
                json!({"actor_id": actor_id, "actor_type": actor_type, "bypass_mode": "always"})
            })
            .collect();
        let mut detail = self.summary(id);
        detail["bypass_actors"] = Value::Array(bypass);
        detail["conditions"] =
            json!({"ref_name": {"include": self.include, "exclude": self.exclude}});
        detail["rules"] = Value::Array(rules);
        detail
    }
}

/// The classic protection of one branch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct GitHubProtection {
    pull_request: Option<(u32, bool)>,
    enforce_admins: bool,
    bypass_users: Vec<String>,
}

impl GitHubProtection {
    /// A protection that requires nothing and exempts administrators.
    #[must_use]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Requires a pull request with `approvals` approving reviews, and with
    /// `code_owners` a review by the code owners.
    #[must_use]
    pub(crate) const fn requiring_pull_request(
        mut self,
        approvals: u32,
        code_owners: bool,
    ) -> Self {
        self.pull_request = Some((approvals, code_owners));
        self
    }

    /// Applies the protection to administrators too.
    #[must_use]
    pub(crate) const fn enforced_on_administrators(mut self) -> Self {
        self.enforce_admins = true;
        self
    }

    /// Lets `login` bypass the pull request requirement.
    #[must_use]
    pub(crate) fn bypassed_by(mut self, login: impl Into<String>) -> Self {
        self.bypass_users.push(login.into());
        self
    }

    fn detail(&self) -> Value {
        let mut detail = json!({"enforce_admins": {"enabled": self.enforce_admins}});
        if let Some((approvals, code_owners)) = self.pull_request {
            let users: Vec<Value> = self
                .bypass_users
                .iter()
                .map(|login| json!({"login": login}))
                .collect();
            detail["required_pull_request_reviews"] = json!({
                "required_approving_review_count": approvals,
                "require_code_owner_reviews": code_owners,
                "bypass_pull_request_allowances": {"users": users, "teams": [], "apps": []},
            });
        }
        detail
    }
}

/// A deployment environment of the repository.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubEnvironment {
    name: String,
    branch_policy: bool,
    reviewers: bool,
}

impl GitHubEnvironment {
    /// An environment that anyone with write access may deploy to.
    #[must_use]
    pub(crate) fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            branch_policy: false,
            reviewers: false,
        }
    }

    /// Limits deployments to protected branches.
    #[must_use]
    pub(crate) const fn limited_to_protected_branches(mut self) -> Self {
        self.branch_policy = true;
        self
    }

    /// Requires reviewers before a job may deploy.
    #[must_use]
    pub(crate) const fn requiring_reviewers(mut self) -> Self {
        self.reviewers = true;
        self
    }

    fn detail(&self) -> Value {
        let rules = if self.reviewers {
            json!([{"id": 1, "type": "required_reviewers", "reviewers": []}])
        } else {
            json!([])
        };
        let policy = if self.branch_policy {
            json!({"protected_branches": true, "custom_branch_policies": false})
        } else {
            Value::Null
        };
        json!({"name": self.name, "protection_rules": rules, "deployment_branch_policy": policy})
    }
}

/// An installation of a GitHub App on the repository's organization.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubInstallation {
    slug: String,
    repositories: Option<Vec<String>>,
    permissions: BTreeMap<String, String>,
}

impl GitHubInstallation {
    /// An installation of the app `slug` on every repository, which holds no
    /// permission yet.
    #[must_use]
    pub(crate) fn new(slug: impl Into<String>) -> Self {
        Self {
            slug: slug.into(),
            repositories: None,
            permissions: BTreeMap::new(),
        }
    }

    /// Limits it to the repositories `names`, each `owner/name`.
    #[must_use]
    pub(crate) fn on_repositories<'name>(
        mut self,
        names: impl IntoIterator<Item = &'name str>,
    ) -> Self {
        self.repositories = Some(names.into_iter().map(str::to_owned).collect());
        self
    }

    /// Grants `permission` at `level`, such as `deployments` at `write`.
    #[must_use]
    pub(crate) fn granting(
        mut self,
        permission: impl Into<String>,
        level: impl Into<String>,
    ) -> Self {
        self.permissions.insert(permission.into(), level.into());
        self
    }
}

/// Everything of this file that a repository holds.
#[derive(Debug, Default)]
pub(crate) struct Conditions {
    accounts: BTreeMap<String, String>,
    teams: BTreeSet<String>,
    rulesets: Vec<GitHubRuleset>,
    protections: BTreeMap<String, GitHubProtection>,
    environments: Vec<GitHubEnvironment>,
    installations: Vec<GitHubInstallation>,
}

/// The identifier of the nth ruleset or installation.
const fn id_of(index: usize) -> u64 {
    index as u64 + 1
}

impl GitHub {
    /// Adds the account `login` of `kind`: `User`, `Bot` or `Organization`,
    /// as GitHub reports `type`.
    pub(crate) fn account(&mut self, login: impl Into<String>, kind: impl Into<String>) {
        self.conditions.accounts.insert(login.into(), kind.into());
    }

    /// Adds the team `team`, written `organization/team`, with no member.
    pub(crate) fn team(&mut self, team: impl Into<String>) {
        self.conditions.teams.insert(team.into());
    }

    /// Adds a ruleset.
    pub(crate) fn ruleset(&mut self, ruleset: GitHubRuleset) {
        self.conditions.rulesets.push(ruleset);
    }

    /// Protects `branch` the classic way.
    pub(crate) fn protect(&mut self, branch: impl Into<String>, protection: GitHubProtection) {
        self.conditions
            .protections
            .insert(branch.into(), protection);
    }

    /// Adds a deployment environment.
    pub(crate) fn environment(&mut self, environment: GitHubEnvironment) {
        self.conditions.environments.push(environment);
    }

    /// Installs an app on the organization.
    pub(crate) fn install(&mut self, installation: GitHubInstallation) {
        self.conditions.installations.push(installation);
    }

    /// Whether `team` exists, from the teams added and the teams that have
    /// members.
    pub(crate) fn knows_team(&self, team: &str) -> bool {
        self.conditions.teams.contains(team) || self.teams.iter().any(|(known, _)| known == team)
    }

    /// The routes outside the repository: accounts, teams and installations.
    pub(super) fn conditions_route(&self, segments: &[&str], target: &Target) -> Option<Response> {
        let owner = self.repository.split('/').next().unwrap_or_default();
        match segments {
            ["users", login] => Some(self.conditions.accounts.get(*login).map_or_else(
                || service::failure(404, "Not Found"),
                |kind| service::reply(200, &json!({"login": login, "type": kind})),
            )),
            ["orgs", organization, "teams", team] => {
                let known = self.knows_team(&format!("{organization}/{team}"));
                Some(if known {
                    service::reply(200, &json!({"slug": team}))
                } else {
                    service::failure(404, "Not Found")
                })
            }
            ["orgs", organization, "installations"] if *organization == owner => {
                let items = self
                    .conditions
                    .installations
                    .iter()
                    .enumerate()
                    .map(|(index, installation)| {
                        json!({"id": id_of(index), "app_slug": installation.slug,
                               "repository_selection": if installation.repositories.is_some() { "selected" } else { "all" },
                               "permissions": installation.permissions})
                    })
                    .collect();
                Some(self.wrapped(items, target, "installations"))
            }
            ["user", "installations", id, "repositories"] => {
                let found = id
                    .parse::<usize>()
                    .ok()
                    .and_then(|id| self.conditions.installations.get(id.checked_sub(1)?))
                    .and_then(|installation| installation.repositories.as_ref());
                Some(found.map_or_else(
                    || service::failure(404, "Not Found"),
                    |names| {
                        let items = names
                            .iter()
                            .map(|name| json!({"full_name": name}))
                            .collect();
                        self.wrapped(items, target, "repositories")
                    },
                ))
            }
            _ => None,
        }
    }

    /// The routes of the repository that this file adds.
    pub(super) fn conditions_repository_route(
        &self,
        rest: &[&str],
        target: &Target,
    ) -> Option<Response> {
        match rest {
            ["rulesets"] => {
                let items = self
                    .conditions
                    .rulesets
                    .iter()
                    .enumerate()
                    .map(|(index, ruleset)| ruleset.summary(id_of(index)))
                    .collect();
                Some(self.page(items, target))
            }
            ["rulesets", id] => Some(
                id.parse::<usize>()
                    .ok()
                    .and_then(|id| Some((id, self.conditions.rulesets.get(id.checked_sub(1)?)?)))
                    .map_or_else(
                        || service::failure(404, "Not Found"),
                        |(id, ruleset)| service::reply(200, &ruleset.detail(id as u64)),
                    ),
            ),
            ["branches", branch @ .., "protection"] => Some(
                self.conditions
                    .protections
                    .get(&branch.join("/"))
                    .map_or_else(
                        || service::failure(404, "Branch not protected"),
                        |protection| service::reply(200, &protection.detail()),
                    ),
            ),
            ["environments"] => {
                let items = self
                    .conditions
                    .environments
                    .iter()
                    .map(GitHubEnvironment::detail)
                    .collect();
                Some(self.wrapped(items, target, "environments"))
            }
            _ => None,
        }
    }

    /// One page of `items` under `field`, with the count of all of them.
    fn wrapped(&self, items: Vec<Value>, target: &Target, field: &str) -> Response {
        let total = items.len();
        let (shown, next) = self.paginate(items, target);
        let mut response = service::reply(200, &json!({"total_count": total, field: shown}));
        if let Some(link) = next {
            response.headers.push(("link".to_owned(), link));
        }
        response
    }
}
