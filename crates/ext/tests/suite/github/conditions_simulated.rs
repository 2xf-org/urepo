//! The questions of the conditions of §9 against the simulated GitHub.

use urepo_core::check::{AccountKind, Conditions, Enforcement, RepositoryAccess, Unanswered};
use urepo_sys::Method;
use urepo_sys::sim::World;

use crate::support::github::{PREFIX, TOKEN, github, sha, world};
use crate::support::github_sim::{
    GitHub as SimulatedGitHub, GitHubEnvironment, GitHubInstallation, GitHubProtection,
    GitHubRuleset,
};

fn served(service: SimulatedGitHub) -> World {
    let mut world = world();
    world.serve(PREFIX, service);
    world
}

fn repository() -> SimulatedGitHub {
    let mut service = SimulatedGitHub::new("acme/shop", TOKEN);
    service.commit(sha('a'), "ann");
    service.branch("main", sha('a'));
    service
}

#[test]
fn the_repository_is_owned_by_the_first_part_of_its_name() {
    let mut world = served(repository());
    let github = github();
    let facts = world
        .run(async |sys| github.repository(sys).await)
        .finished()
        .expect("the run is not killed")
        .expect("the service answers");
    assert_eq!(facts.owner, "acme");
    assert_eq!(facts.default_branch, "main");
}

#[test]
fn accounts_and_teams_are_found_by_name_and_a_bot_login_survives_its_brackets() {
    let mut service = repository();
    service.account("ann", "User");
    service.account("urepo[bot]", "Bot");
    service.team("acme/owners");
    service.team_member("acme/portal", "ann");
    let mut world = served(service);
    let github = github();
    let (ann, app, nobody, owners, portal, absent) = world
        .run(async |sys| {
            (
                github.account(sys, "ann").await,
                github.account(sys, "urepo[bot]").await,
                github.account(sys, "nobody").await,
                github.team_exists(sys, "acme", "owners").await,
                github.team_exists(sys, "acme", "portal").await,
                github.team_exists(sys, "acme", "absent").await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(
        ann.expect("answered").map(|account| account.kind),
        Some(AccountKind::User)
    );
    assert_eq!(
        app.expect("answered").map(|account| account.kind),
        Some(AccountKind::Bot)
    );
    assert_eq!(nobody, Ok(None));
    assert_eq!(owners, Ok(true));
    assert_eq!(portal, Ok(true));
    assert_eq!(absent, Ok(false));
}

#[test]
fn rulesets_are_listed_across_pages_and_a_tag_ruleset_is_left_out() {
    let mut service = repository().with_page_size(1);
    service.ruleset(
        GitHubRuleset::new("protect main")
            .including("~DEFAULT_BRANCH")
            .requiring_pull_request(1, true),
    );
    service.ruleset(
        GitHubRuleset::new("org")
            .of_the_organization()
            .including("~ALL")
            .enforced_as("evaluate"),
    );
    service.protect(
        "main",
        GitHubProtection::new()
            .requiring_pull_request(1, false)
            .bypassed_by("ann"),
    );
    let mut world = served(service);
    let github = github();
    let rulesets = world
        .run(async |sys| github.rulesets(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the service answers");
    let names: Vec<&str> = rulesets
        .iter()
        .map(|ruleset| ruleset.name.as_str())
        .collect();
    assert_eq!(names, ["protect main", "org", "branch protection"]);
    assert_eq!(rulesets[1].enforcement, Enforcement::Evaluate);
    assert_eq!(rulesets[2].exempt, ["administrators", "ann"]);
}

#[test]
fn an_unprotected_branch_has_no_classic_protection() {
    let mut world = served(repository());
    let github = github();
    let rulesets = world
        .run(async |sys| github.rulesets(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the service answers");
    assert!(rulesets.is_empty());
}

#[test]
fn a_file_of_the_branch_is_read_and_another_is_none() {
    let mut service = repository();
    service.file("main", ".github/CODEOWNERS", "/urepo.toml @acme/owners\n");
    let mut world = served(service);
    let github = github();
    let (found, missing) = world
        .run(async |sys| {
            (
                github.file(sys, "main", ".github/CODEOWNERS").await,
                github.file(sys, "main", "CODEOWNERS").await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, Ok(Some("/urepo.toml @acme/owners\n".to_owned())));
    assert_eq!(missing, Ok(None));
}

#[test]
fn environments_are_listed_across_pages() {
    let mut service = repository().with_page_size(1);
    service.environment(GitHubEnvironment::new("prod:hub").limited_to_protected_branches());
    service.environment(GitHubEnvironment::new("prod:portal").requiring_reviewers());
    service.environment(GitHubEnvironment::new("staging"));
    let mut world = served(service);
    let github = github();
    let environments = world
        .run(async |sys| github.environments(sys).await)
        .finished()
        .expect("the run is not killed")
        .expect("the service answers");
    let seen: Vec<(&str, bool)> = environments
        .iter()
        .map(|environment| (environment.name.as_str(), environment.restricts()))
        .collect();
    assert_eq!(
        seen,
        [
            ("prod:hub", true),
            ("prod:portal", true),
            ("staging", false)
        ]
    );
}

#[test]
fn an_installation_on_every_repository_and_one_on_selected_repositories_are_told_apart() {
    let mut service = repository();
    service.install(GitHubInstallation::new("urepo").granting("deployments", "write"));
    service.install(
        GitHubInstallation::new("other")
            .on_repositories(["acme/other"])
            .granting("issues", "write"),
    );
    service.install(
        GitHubInstallation::new("mine")
            .on_repositories(["acme/shop"])
            .granting("issues", "write"),
    );
    let mut world = served(service);
    let github = github();
    let (all, other, mine, absent) = world
        .run(async |sys| {
            (
                github.installation(sys, "urepo").await,
                github.installation(sys, "other").await,
                github.installation(sys, "mine").await,
                github.installation(sys, "nothing").await,
            )
        })
        .finished()
        .expect("the run is not killed");
    let all = all.expect("answered").expect("installed");
    assert_eq!(all.access, RepositoryAccess::All);
    assert!(all.can_write("deployments") && !all.can_write("issues"));
    assert_eq!(
        other.expect("answered").expect("installed").access,
        RepositoryAccess::Selected {
            includes_repository: false
        }
    );
    assert_eq!(
        mine.expect("answered").expect("installed").access,
        RepositoryAccess::Selected {
            includes_repository: true
        }
    );
    assert_eq!(absent, Ok(None));
}

#[test]
fn a_service_that_refuses_a_permission_is_a_denial_naming_it() {
    let mut service = repository();
    service.deny(Method::Get, "/repos/acme/shop/rulesets");
    service.deny(Method::Get, "/orgs/acme/installations");
    let mut world = served(service);
    let github = github();
    let (rulesets, installation) = world
        .run(async |sys| {
            (
                github.rulesets(sys, "main").await,
                github.installation(sys, "urepo").await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(
        rulesets,
        Err(Unanswered::Denied {
            needs: "administration: read".to_owned()
        })
    );
    assert_eq!(
        installation,
        Err(Unanswered::Denied {
            needs: "organization_administration: read".to_owned()
        })
    );
}

#[test]
fn a_wrong_token_is_a_failure_that_names_the_variables() {
    let mut world = world();
    world.set_variable("GITHUB_TOKEN", "ghs_Wrong");
    world.serve(PREFIX, repository());
    let github = github();
    let error = world
        .run(async |sys| github.repository(sys).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("the service refuses the token");
    let Unanswered::Failed { reason } = error else {
        panic!("a 401 is a failure");
    };
    assert!(reason.contains("GITHUB_TOKEN or GH_TOKEN"), "{reason}");
    assert!(!reason.contains("ghs_Wrong"));
}
