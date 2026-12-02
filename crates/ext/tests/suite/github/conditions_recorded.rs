//! The questions of the conditions of §9 against recorded exchanges
//! (hand-written for now, see `fixtures/github/README.md`).

use std::collections::BTreeMap;

use urepo_core::check::{
    Account, AccountKind, Conditions, DeploymentEnvironment, Enforcement, Installation,
    PullRequestRule, RefPatterns, RepositoryAccess, RepositoryFacts, RulesetOrigin, Unanswered,
};

use crate::support::github::{TOKEN, github, world};
use crate::support::replay::{assert_complete, fixture, replaying};

#[test]
fn every_conditions_fixture_says_it_was_not_recorded_from_the_real_system() {
    for text in [
        fixture!("conditions_accounts"),
        fixture!("conditions_denied"),
        fixture!("conditions_environments"),
        fixture!("conditions_file"),
        fixture!("conditions_installations"),
        fixture!("conditions_no_rules"),
        fixture!("conditions_repository"),
        fixture!("conditions_rulesets"),
    ] {
        assert!(
            text.starts_with("{\n  \"provenance\":")
                && text.contains("Not yet recorded from the real system"),
            "a hand-written fixture says so at its top"
        );
    }
}

#[test]
fn the_repository_says_who_owns_it_and_which_branch_it_opens_on() {
    let mut world = replaying(fixture!("conditions_repository"));
    let github = github();
    let facts = world
        .run(async |sys| github.repository(sys).await)
        .finished()
        .expect("the run is not killed")
        .expect("the recording answers");
    assert_eq!(
        facts,
        RepositoryFacts {
            owner: "acme".to_owned(),
            default_branch: "main".to_owned()
        }
    );
    assert_complete(&mut world);
}

#[test]
fn accounts_come_back_with_their_kind_and_a_missing_one_is_none() {
    let mut world = replaying(fixture!("conditions_accounts"));
    let github = github();
    let (ann, app, organization, ghost, owners, missing) = world
        .run(async |sys| {
            (
                github.account(sys, "ann").await,
                github.account(sys, "urepo[bot]").await,
                github.account(sys, "acme").await,
                github.account(sys, "ghost").await,
                github.team_exists(sys, "acme", "owners").await,
                github.team_exists(sys, "acme", "missing").await,
            )
        })
        .finished()
        .expect("the run is not killed");
    let account = |login: &str, kind| {
        Some(Account {
            login: login.to_owned(),
            kind,
        })
    };
    assert_eq!(ann, Ok(account("ann", AccountKind::User)));
    assert_eq!(app, Ok(account("urepo[bot]", AccountKind::Bot)));
    assert_eq!(organization, Ok(account("acme", AccountKind::Organization)));
    assert_eq!(ghost, Ok(None));
    assert_eq!(owners, Ok(true));
    assert_eq!(missing, Ok(false));
    assert_complete(&mut world);
}

#[test]
fn rulesets_come_with_who_may_bypass_them_and_the_classic_protection_with_its_allowances() {
    let mut world = replaying(fixture!("conditions_rulesets"));
    let github = github();
    let rulesets = world
        .run(async |sys| github.rulesets(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_eq!(rulesets.len(), 3, "the ruleset of tags is left out");

    let main = &rulesets[0];
    assert_eq!(main.name, "protect main");
    assert_eq!(main.origin, RulesetOrigin::Ruleset);
    assert_eq!(main.enforcement, Enforcement::Active);
    assert_eq!(
        main.refs,
        Some(RefPatterns {
            include: vec!["~DEFAULT_BRANCH".to_owned()],
            exclude: Vec::new()
        })
    );
    assert_eq!(main.exempt, ["RepositoryRole 5", "OrganizationAdmin"]);
    assert_eq!(
        main.pull_request,
        Some(PullRequestRule {
            approvals: 2,
            code_owners: true
        })
    );

    let evaluated = &rulesets[1];
    assert_eq!(evaluated.enforcement, Enforcement::Evaluate);
    assert_eq!(evaluated.pull_request, None);

    let classic = &rulesets[2];
    assert_eq!(classic.origin, RulesetOrigin::BranchProtection);
    assert_eq!(classic.refs, None);
    assert_eq!(
        classic.exempt,
        [
            "administrators",
            "ann",
            "team release-captains",
            "app urepo"
        ]
    );
    assert_eq!(
        classic.pull_request,
        Some(PullRequestRule {
            approvals: 1,
            code_owners: true
        })
    );
    assert_complete(&mut world);
}

#[test]
fn a_branch_with_no_ruleset_and_no_protection_has_no_rules() {
    let mut world = replaying(fixture!("conditions_no_rules"));
    let github = github();
    let rulesets = world
        .run(async |sys| github.rulesets(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert!(rulesets.is_empty());
    assert_complete(&mut world);
}

#[test]
fn a_file_is_decoded_from_base64_and_a_missing_one_is_none() {
    let mut world = replaying(fixture!("conditions_file"));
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
    assert_eq!(
        found,
        Ok(Some(
            "/urepo.toml @acme/owners\n/.urepo/ @acme/owners\n".to_owned()
        ))
    );
    assert_eq!(missing, Ok(None));
    assert_complete(&mut world);
}

#[test]
fn environments_are_read_across_pages_with_what_limits_each() {
    let mut world = replaying(fixture!("conditions_environments"));
    let github = github();
    let environments = world
        .run(async |sys| github.environments(sys).await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    let expected = [
        ("prod:hub", true, false),
        ("prod:portal:clinic-a", false, true),
        ("staging:hub", false, false),
    ]
    .map(|(name, branch_policy, reviewers)| DeploymentEnvironment {
        name: name.to_owned(),
        branch_policy,
        reviewers,
    });
    assert_eq!(environments, expected);
    assert_complete(&mut world);
}

#[test]
fn an_installation_on_selected_repositories_is_checked_against_the_list() {
    let mut world = replaying(fixture!("conditions_installations"));
    let github = github();
    let installation = world
        .run(async |sys| github.installation(sys, "urepo").await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_eq!(
        installation,
        Some(Installation {
            access: RepositoryAccess::Selected {
                includes_repository: true
            },
            permissions: BTreeMap::from(
                [
                    ("deployments", "write"),
                    ("issues", "write"),
                    ("metadata", "read"),
                    ("pull_requests", "write")
                ]
                .map(|(name, level)| (name.to_owned(), level.to_owned()))
            ),
        })
    );
    assert_complete(&mut world);
}

#[test]
fn a_refused_permission_and_a_rejected_token_are_unanswered_and_never_show_the_token() {
    let mut world = replaying(fixture!("conditions_denied"));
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
    let Err(Unanswered::Failed { reason }) = installation else {
        panic!("a 401 is a failure, not a permission");
    };
    assert!(reason.contains("GITHUB_TOKEN or GH_TOKEN"), "{reason}");
    assert!(!reason.contains(TOKEN));
    assert_complete(&mut world);
}

#[test]
fn without_a_token_nothing_is_asked_and_the_answer_says_so() {
    let mut world = world();
    world.set_variable("GITHUB_TOKEN", "");
    let github = github();
    let answer = world
        .run(async |sys| github.repository(sys).await)
        .finished()
        .expect("the run is not killed");
    assert_eq!(answer, Err(Unanswered::NoToken));
}
