//! A workspace in a simulated world, a fake GitHub that can be made to
//! break one condition at a time, and the call that checks.

use std::collections::{BTreeMap, BTreeSet};

use urepo_core::check;
use urepo_core::check::{
    Account, AccountKind, Asked, Check, CheckName, CheckStatus, Conditions, ConfigCheckRequest,
    ConfigCheckView, DeploymentEnvironment, Enforcement, Installation, ProjectChecks,
    PullRequestRule, RefPatterns, RepositoryAccess, RepositoryFacts, Ruleset, RulesetOrigin,
    Strictness, Unanswered,
};
use urepo_core::config::{FileCheck, LockFile};
use urepo_core::extension::ExtensionError;
use urepo_core::model::Project;
use urepo_core::tool::Catalog;
use urepo_sys::Sys;
use urepo_sys::sim::World;

use super::session;
use super::world::{self, ROOT};

/// The running `urepo`, which is the version the root file pins.
pub(crate) const VERSION: &str = "0.1.0";

pub(crate) const ROOT_FILE: &str = r#"[workspace]
name    = "shop"
urepo = "0.1.0"

[tools]
uv = "0.6.0"

[environment.staging]
source = "main"
auto   = true

[environment.prod]
after     = "staging"
approvals = 1
approvers = ["ann", "acme/owners"]
"#;

pub(crate) const PROJECT_FILE: &str = r#"[project]
name = "hub"

[task.pause]
run     = "pause hub"
secrets = ["HUB_PAUSE_KEY"]

[task.resume]
run = "resume hub"

[release.prod]
apply   = "deploy {project} {environment} {instance} {commit}"
before  = ["pause"]
finally = ["resume"]
"#;

pub(crate) const CODEOWNERS: &str = "/.urepo/ @acme/owners\n/hub/urepo.toml @acme/owners\n";

/// A lock file that matches the workspace on Linux on x86-64: `urepo` and
/// `uv 0.6.0`.
pub(crate) fn lock_file() -> LockFile {
    let platform = "linux-x86_64"
        .parse::<urepo_sys::Platform>()
        .expect("a platform");
    let source = Catalog::bundled()
        .source(
            &"uv".parse().expect("a tool"),
            &"0.6.0".parse().expect("a version"),
            platform,
        )
        .expect("the catalog knows uv");
    let hash = format!("sha256:{}", "a".repeat(64));
    let text = format!(
        "v = 1\n\n[urepo]\nversion = \"{VERSION}\"\n\n[urepo.checksums]\nlinux-x86_64 = \"{hash}\"\n\n\
         [tools.uv.\"0.6.0\".linux-x86_64]\nurl = \"{}\"\nhash = \"{hash}\"\n",
        source.url
    );
    LockFile::parse(&text).expect("the lock file reads")
}

/// A world with the workspace of the tests, a laptop's variables and the
/// lock that matches it.
pub(crate) fn world() -> World {
    let mut world = World::new(5);
    let lock = lock_file().to_toml();
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", ROOT_FILE),
            ("hub/urepo.toml", PROJECT_FILE),
            (".urepo/urepo.lock", &lock),
        ],
    );
    world.set_current_folder(ROOT);
    world
}

/// GitHub's answers to the conditions, faked at the trait because the real
/// client lives in `urepo-ext`; `urepo_sys::sim::GitHub` models the same
/// answers over HTTP for the client's own tests.
#[derive(Clone)]
pub(crate) struct FakeConditions {
    pub(crate) repository: Result<RepositoryFacts, Unanswered>,
    pub(crate) accounts: BTreeMap<String, Account>,
    pub(crate) teams: BTreeSet<(String, String)>,
    pub(crate) rulesets: Result<Vec<Ruleset>, Unanswered>,
    pub(crate) files: BTreeMap<String, String>,
    pub(crate) environments: Result<Vec<DeploymentEnvironment>, Unanswered>,
    pub(crate) installation: Result<Option<Installation>, Unanswered>,
}

impl FakeConditions {
    /// A repository of `acme` where every condition holds.
    pub(crate) fn compliant() -> Self {
        let ann = Account {
            login: "ann".to_owned(),
            kind: AccountKind::User,
        };
        Self {
            repository: Ok(RepositoryFacts {
                owner: "acme".to_owned(),
                default_branch: "main".to_owned(),
            }),
            accounts: BTreeMap::from([("ann".to_owned(), ann)]),
            teams: BTreeSet::from([("acme".to_owned(), "owners".to_owned())]),
            rulesets: Ok(vec![protecting_ruleset()]),
            files: BTreeMap::from([(".github/CODEOWNERS".to_owned(), CODEOWNERS.to_owned())]),
            environments: Ok(vec![DeploymentEnvironment {
                name: "prod:hub".to_owned(),
                branch_policy: true,
                reviewers: false,
            }]),
            installation: Ok(Some(Installation {
                access: RepositoryAccess::All,
                permissions: BTreeMap::from([
                    ("pull_requests".to_owned(), "write".to_owned()),
                    ("issues".to_owned(), "write".to_owned()),
                    ("deployments".to_owned(), "write".to_owned()),
                ]),
            })),
        }
    }

    /// The same repository seen with no token: no question is answered.
    pub(crate) fn without_token() -> Self {
        Self {
            repository: Err(Unanswered::NoToken),
            accounts: BTreeMap::new(),
            teams: BTreeSet::new(),
            rulesets: Err(Unanswered::NoToken),
            files: BTreeMap::new(),
            environments: Err(Unanswered::NoToken),
            installation: Err(Unanswered::NoToken),
        }
    }
}

/// A ruleset on the default branch that requires a pull request and review
/// by code owners, and exempts nobody.
pub(crate) fn protecting_ruleset() -> Ruleset {
    Ruleset {
        name: "main".to_owned(),
        origin: RulesetOrigin::Ruleset,
        enforcement: Enforcement::Active,
        refs: Some(RefPatterns {
            include: vec!["~DEFAULT_BRANCH".to_owned()],
            exclude: Vec::new(),
        }),
        exempt: Vec::new(),
        pull_request: Some(PullRequestRule {
            approvals: 1,
            code_owners: true,
        }),
    }
}

impl Conditions for FakeConditions {
    fn repository<'call>(&'call self, _sys: &'call dyn Sys) -> Asked<'call, RepositoryFacts> {
        Box::pin(async move { self.repository.clone() })
    }

    fn account<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        login: &'call str,
    ) -> Asked<'call, Option<Account>> {
        Box::pin(async move { Ok(self.accounts.get(login).cloned()) })
    }

    fn team_exists<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        organization: &'call str,
        team: &'call str,
    ) -> Asked<'call, bool> {
        Box::pin(async move {
            Ok(self
                .teams
                .contains(&(organization.to_owned(), team.to_owned())))
        })
    }

    fn rulesets<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        _branch: &'call str,
    ) -> Asked<'call, Vec<Ruleset>> {
        Box::pin(async move { self.rulesets.clone() })
    }

    fn file<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        _branch: &'call str,
        path: &'call str,
    ) -> Asked<'call, Option<String>> {
        Box::pin(async move { Ok(self.files.get(path).cloned()) })
    }

    fn environments<'call>(
        &'call self,
        _sys: &'call dyn Sys,
    ) -> Asked<'call, Vec<DeploymentEnvironment>> {
        Box::pin(async move { self.environments.clone() })
    }

    fn installation<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        _app: &'call str,
    ) -> Asked<'call, Option<Installation>> {
        Box::pin(async move { self.installation.clone() })
    }
}

/// Images that every project has no problem with.
pub(crate) struct NoImageProblems;

impl ProjectChecks for NoImageProblems {
    fn check(&self, _sys: &dyn Sys, _project: &Project) -> Result<Vec<FileCheck>, ExtensionError> {
        Ok(Vec::new())
    }
}

/// Runs `urepo config check` in `world` against `fake`, as the version
/// `running`.
pub(crate) fn check(
    world: &mut World,
    fake: &FakeConditions,
    running: &str,
    strictness: Strictness,
) -> ConfigCheckView {
    let running = running.parse().expect("a version");
    world
        .run(async |sys| {
            let request = ConfigCheckRequest {
                running: &running,
                strictness,
                conditions: fake,
                images: &NoImageProblems,
            };
            check::workspace(&session::empty(sys), &request).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the workspace reads")
}

/// The check `name` of `view`.
pub(crate) fn find(view: &ConfigCheckView, name: CheckName) -> &Check {
    view.checks
        .iter()
        .find(|check| check.name == name)
        .unwrap_or_else(|| panic!("the view has no check {name:?}: {:#?}", view.checks))
}

/// The status of the check `name`.
pub(crate) fn status(view: &ConfigCheckView, name: CheckName) -> CheckStatus {
    find(view, name).status
}

/// The three conditions, in the order of the specification.
pub(crate) const CONDITIONS: [CheckName; 3] = [
    CheckName::DeploymentCredentials,
    CheckName::AgentIdentity,
    CheckName::ProtectedMain,
];
