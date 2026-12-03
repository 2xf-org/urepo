//! The three conditions of §9 and the urepo app, one broken at a time.

use std::collections::BTreeMap;

use urepo_core::check::{
    Account, AccountKind, CheckName, CheckStatus, DeploymentEnvironment, Enforcement, Installation,
    RepositoryAccess, Strictness, Unanswered,
};

use crate::support::check::{
    self, CONDITIONS, FakeConditions, VERSION, check, find, protecting_ruleset, status, world,
};
use crate::support::world;

fn only_problem(view: &urepo_core::check::ConfigCheckView, name: CheckName) -> String {
    let problems = &find(view, name).problems;
    assert_eq!(problems.len(), 1, "{problems:#?}");
    problems[0].clone()
}

#[test]
fn a_compliant_repository_passes_every_condition_and_the_app() {
    let mut world = world();
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Strict,
    );
    for name in CONDITIONS.into_iter().chain([CheckName::UrepoApp]) {
        assert_eq!(status(&view, name), CheckStatus::Passed, "{name:?}");
    }
    assert_eq!(view.problems, 0, "{:#?}", view.checks);
}

#[test]
fn a_platform_token_on_a_laptop_breaks_the_first_condition_and_is_never_printed() {
    let mut world = world();
    world.set_variable("VERCEL_TOKEN", "vc_SecretValue");
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let problem = only_problem(&view, CheckName::DeploymentCredentials);
    assert!(problem.starts_with("VERCEL_TOKEN is set outside continuous integration"));
    assert!(!format!("{view:?}").contains("vc_SecretValue"));
    assert_eq!(status(&view, CheckName::AgentIdentity), CheckStatus::Passed);
    assert_eq!(status(&view, CheckName::ProtectedMain), CheckStatus::Passed);
    assert_eq!(view.problems, 1);
}

#[test]
fn a_secret_that_a_release_task_names_is_a_credential_a_laptop_must_not_hold() {
    let mut world = world();
    world.set_variable("HUB_PAUSE_KEY", "k");
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let problem = only_problem(&view, CheckName::DeploymentCredentials);
    assert!(
        problem.contains("`secrets` of task `hub:pause`"),
        "{problem}"
    );
    assert!(problem.contains("release.prod.before"), "{problem}");
}

#[test]
fn the_same_variables_are_not_inspected_in_continuous_integration() {
    let mut world = world();
    world.set_variable("GITHUB_ACTIONS", "true");
    world.set_variable("VERCEL_TOKEN", "vc");
    world.set_variable("HUB_PAUSE_KEY", "k");
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    assert_eq!(
        status(&view, CheckName::DeploymentCredentials),
        CheckStatus::Passed
    );
}

#[test]
fn a_release_environment_that_anyone_may_deploy_to_breaks_the_first_condition() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    fake.environments = Ok(vec![DeploymentEnvironment {
        name: "prod:hub".to_owned(),
        branch_policy: false,
        reviewers: false,
    }]);
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problem = only_problem(&view, CheckName::DeploymentCredentials);
    assert!(problem.contains("`prod:hub`"), "{problem}");
}

/// A check workflow with store keys runs in `urepo-trusted` and `urepo-pr`,
/// so each must exist, and `urepo-trusted` must limit its branches.
#[test]
fn a_check_workflow_with_keys_needs_its_two_environments() {
    let mut world = world();
    world::write(
        &mut world,
        &[(
            ".github/workflows/check.yml",
            "environment:\n  name: ${{ github.event_name == 'pull_request' && 'urepo-pr' || 'urepo-trusted' }}\n",
        )],
    );
    let mut fake = FakeConditions::compliant();
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problems = &find(&view, CheckName::DeploymentCredentials).problems;
    assert_eq!(problems.len(), 2, "{problems:#?}");
    assert!(problems[0].contains("`urepo-trusted`, which does not exist"));
    assert!(problems[1].contains("`urepo-pr`, which does not exist"));

    let environment = |name: &str| DeploymentEnvironment {
        name: name.to_owned(),
        branch_policy: false,
        reviewers: false,
    };
    fake.environments = Ok(vec![environment("urepo-trusted"), environment("urepo-pr")]);
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problem = only_problem(&view, CheckName::DeploymentCredentials);
    assert!(
        problem.contains("limits no deployment branches"),
        "{problem}"
    );

    fake.environments = Ok(vec![
        DeploymentEnvironment {
            branch_policy: true,
            ..environment("urepo-trusted")
        },
        environment("urepo-pr"),
    ]);
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    assert_eq!(
        status(&view, CheckName::DeploymentCredentials),
        CheckStatus::Passed
    );
}

#[test]
fn an_approver_that_is_a_bot_breaks_the_second_condition() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    fake.accounts.insert(
        "ann".to_owned(),
        Account {
            login: "ann".to_owned(),
            kind: AccountKind::Bot,
        },
    );
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problem = only_problem(&view, CheckName::AgentIdentity);
    assert!(problem.starts_with("`ann` is a bot account"), "{problem}");
    assert_eq!(
        status(&view, CheckName::DeploymentCredentials),
        CheckStatus::Passed
    );
    assert_eq!(status(&view, CheckName::ProtectedMain), CheckStatus::Passed);
}

#[test]
fn the_app_listed_as_an_approver_is_caught_by_its_login_without_asking_github() {
    let mut world = world();
    let root = check::ROOT_FILE.replace(
        "approvers = [\"ann\", \"acme/owners\"]",
        "approvers = [\"ann\", \"urepo[bot]\"]",
    );
    world::write(&mut world, &[(".urepo/urepo.toml", &root)]);
    let view = check(
        &mut world,
        &FakeConditions::without_token(),
        VERSION,
        Strictness::Lenient,
    );
    let check = find(&view, CheckName::AgentIdentity);
    assert_eq!(check.status, CheckStatus::Failed);
    assert!(check.problems[0].starts_with("`urepo[bot]` is a bot account"));
}

#[test]
fn an_approver_that_is_no_account_and_a_team_of_another_organization_are_reported() {
    let mut world = world();
    let root = check::ROOT_FILE.replace(
        "approvers = [\"ann\", \"acme/owners\"]",
        "approvers = [\"ghost\", \"other/owners\", \"acme/missing\"]",
    );
    world::write(&mut world, &[(".urepo/urepo.toml", &root)]);
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let problems = find(&view, CheckName::AgentIdentity).problems.join("\n");
    assert!(problems.contains("`ghost` in approvers is not a GitHub account"));
    assert!(problems.contains("`other/owners` is not a team of acme"));
    assert!(problems.contains("acme has no team `missing`"));
}

#[test]
fn a_main_branch_with_no_rule_breaks_the_third_condition() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    fake.rulesets = Ok(Vec::new());
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problems = &find(&view, CheckName::ProtectedMain).problems;
    assert!(
        problems[0].contains("requires a pull request"),
        "{problems:?}"
    );
    assert!(problems[1].contains("code owners"), "{problems:?}");
    assert_eq!(
        status(&view, CheckName::DeploymentCredentials),
        CheckStatus::Passed
    );
    assert_eq!(status(&view, CheckName::AgentIdentity), CheckStatus::Passed);
}

#[test]
fn a_branch_that_takes_pushes_asks_for_no_rule_and_says_who_can_change_releases() {
    let mut world = world();
    let root = check::ROOT_FILE.replace("auto   = true\n", "auto   = true\npushes = true\n");
    world::write(&mut world, &[(".urepo/urepo.toml", &root)]);
    let mut fake = FakeConditions::compliant();
    fake.rulesets = Ok(Vec::new());
    fake.files = BTreeMap::new();
    let view = check(&mut world, &fake, VERSION, Strictness::Strict);
    let protection = find(&view, CheckName::ProtectedMain);
    assert_eq!(protection.status, CheckStatus::Passed, "{protection:#?}");
    assert_eq!(protection.notes.len(), 1, "{protection:#?}");
    assert!(protection.notes[0].contains("`main` takes pushes without a pull request"));
    assert!(protection.notes[0].contains("[environment.staging]"));
    assert!(protection.notes[0].contains("without review"));
}

#[test]
fn a_ruleset_that_exempts_an_account_is_not_enough() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    let mut ruleset = protecting_ruleset();
    ruleset.exempt = vec!["the repository role admin".to_owned()];
    fake.rulesets = Ok(vec![ruleset]);
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problems = find(&view, CheckName::ProtectedMain).problems.join("\n");
    assert!(problems.contains("exempts someone"), "{problems}");
    assert!(problems.contains("the repository role admin"), "{problems}");
}

#[test]
fn a_ruleset_that_only_evaluates_enforces_nothing() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    let mut ruleset = protecting_ruleset();
    ruleset.enforcement = Enforcement::Evaluate;
    fake.rulesets = Ok(vec![ruleset]);
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problems = find(&view, CheckName::ProtectedMain).problems.join("\n");
    assert!(
        problems.contains("ruleset `main` is not enforced"),
        "{problems}"
    );
}

#[test]
fn a_ruleset_for_another_branch_does_not_protect_the_main_branch() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    let mut ruleset = protecting_ruleset();
    ruleset.refs = Some(urepo_core::check::RefPatterns {
        include: vec!["refs/heads/release/*".to_owned()],
        exclude: Vec::new(),
    });
    fake.rulesets = Ok(vec![ruleset]);
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    assert_eq!(status(&view, CheckName::ProtectedMain), CheckStatus::Failed);
}

#[test]
fn a_codeowners_file_that_leaves_release_files_unowned_is_reported_with_the_files() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    fake.files.insert(
        ".github/CODEOWNERS".to_owned(),
        "/.urepo/urepo.toml @acme/owners\n".to_owned(),
    );
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problem = only_problem(&view, CheckName::ProtectedMain);
    assert!(
        problem.contains(".urepo/releases/prod/hub.toml")
            && problem.contains("hub/urepo.toml")
            && !problem.contains(".urepo/urepo.toml"),
        "{problem}"
    );
}

#[test]
fn a_main_branch_with_no_codeowners_file_is_reported() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    fake.files.clear();
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problem = only_problem(&view, CheckName::ProtectedMain);
    assert!(problem.contains("no CODEOWNERS file"), "{problem}");
}

#[test]
fn an_app_that_is_not_installed_or_lacks_a_permission_is_reported() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    fake.installation = Ok(None);
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    assert!(only_problem(&view, CheckName::UrepoApp).contains("is not installed"));

    let mut fake = FakeConditions::compliant();
    fake.installation = Ok(Some(Installation {
        access: RepositoryAccess::Selected {
            includes_repository: false,
        },
        permissions: BTreeMap::from([("issues".to_owned(), "write".to_owned())]),
    }));
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let problems = find(&view, CheckName::UrepoApp).problems.join("\n");
    assert!(problems.contains("not on this repository"));
    assert!(problems.contains("`pull_requests: write`"));
    assert!(problems.contains("`deployments: write`"));
    assert!(!problems.contains("cannot write comments"));
}

#[test]
fn a_denied_question_is_not_checked_and_a_pass_is_never_claimed() {
    let mut world = world();
    let mut fake = FakeConditions::compliant();
    fake.rulesets = Err(Unanswered::Denied {
        needs: "administration: read".to_owned(),
    });
    let view = check(&mut world, &fake, VERSION, Strictness::Lenient);
    let check = find(&view, CheckName::ProtectedMain);
    assert_eq!(check.status, CheckStatus::NotChecked);
    assert!(
        check.not_checked[0].contains("administration: read"),
        "{check:?}"
    );
    assert_eq!(view.problems, 0);
}

/// Checks that a workspace with no environment and no `github` extension, which releases nothing,
/// is not asked the GitHub release conditions, so they never show as not checked.
#[test]
fn a_workspace_that_releases_nothing_skips_the_release_conditions() {
    let mut world = world();
    world::write(
        &mut world,
        &[
            (
                ".urepo/urepo.toml",
                "[workspace]\nname = \"shop\"\nurepo = \"0.1.0\"\n\n[tools]\nuv = \"0.6.0\"\n",
            ),
            ("hub/urepo.toml", "[project]\nname = \"hub\"\n"),
        ],
    );
    let view = check(
        &mut world,
        &FakeConditions::without_token(),
        VERSION,
        Strictness::Strict,
    );
    for name in CONDITIONS.into_iter().chain([CheckName::UrepoApp]) {
        assert!(
            view.checks.iter().all(|check| check.name != name),
            "{name:?} ran"
        );
    }
    assert_eq!(view.unchecked, 0, "{:#?}", view.checks);
}
