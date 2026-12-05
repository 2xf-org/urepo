//! What goes wrong: GitHub's refusals, a missing credential, and the rule
//! that the token never shows.

use urepo_old_core::model::{EnvironmentName, ProjectName};
use urepo_old_core::release::{Forge, ReleaseError, ReleaseState};
use urepo_old_core::{ExitStatus, Fault};
use urepo_sys::sim::{Behaviour, World};

use crate::support::github::{TOKEN, commit, github, sha, world};
use crate::support::replay::{assert_complete, fixture, misses, replaying};

fn reason(error: ReleaseError) -> String {
    match error {
        ReleaseError::Forge { reason, .. } => reason,
        other => panic!("expected a github error, got {other}"),
    }
}

/// The reason of an error that the caller's variables cause, which exits 2.
fn setup(error: ReleaseError) -> String {
    assert_eq!(error.exit_status(), ExitStatus::Invalid, "{error}");
    match error {
        ReleaseError::Setup { reason } => reason,
        other => panic!("expected the caller's setup to be wrong, got {other}"),
    }
}

#[test]
fn each_status_names_the_endpoint_and_says_what_to_do_and_none_shows_the_token() {
    let mut world = replaying(fixture!("failures"));
    let github = github();
    let (first, second) = (commit(&sha('1')), commit(&sha('2')));
    let prod: EnvironmentName = "prod".parse().expect("an environment");
    let hub: ProjectName = "hub".parse().expect("a project");
    let reasons = world
        .run(async |sys| {
            vec![
                github.branch_head(sys, "unauthorized").await.err(),
                github
                    .record_release(sys, &prod, &hub, &first, None, ReleaseState::Success)
                    .await
                    .err(),
                github.branch_head(sys, "gone").await.err(),
                github
                    .record_release(sys, &prod, &hub, &second, None, ReleaseState::Success)
                    .await
                    .err(),
                github.branch_head(sys, "limited").await.err(),
                github.branch_head(sys, "broken").await.err(),
            ]
        })
        .finished()
        .expect("the run is not killed");
    let reasons: Vec<String> = reasons
        .into_iter()
        .map(|error| reason(error.expect("every call is refused")))
        .collect();
    let expectations = [
        &[
            "GET /repos/acme/shop/branches/unauthorized",
            "401",
            "GITHUB_TOKEN or GH_TOKEN",
        ][..],
        &[
            "POST /repos/acme/shop/deployments",
            "403",
            "permission `deployments: write`",
            "Resource not accessible by integration",
        ],
        &[
            "GET /repos/acme/shop/branches/gone",
            "404",
            "cannot see it",
            "Branch not found",
        ],
        &[
            "POST /repos/acme/shop/deployments",
            "422",
            "No ref found for",
        ],
        &["rate limit", "403"],
        &[
            "GET /repos/acme/shop/branches/broken",
            "502",
            "Server Error",
        ],
    ];
    for (reason, expected) in reasons.iter().zip(expectations) {
        for part in expected {
            assert!(reason.contains(part), "`{part}` is missing from `{reason}`");
        }
        assert!(!reason.contains(TOKEN), "the token is in `{reason}`");
    }
    assert!(!world.trace().to_string().contains(TOKEN));
    assert_complete(&mut world);
}

#[test]
fn a_request_with_no_recording_fails_and_is_listed() {
    let mut world = replaying(fixture!("branch_head"));
    let github = github();
    let error = world
        .run(async |sys| github.branch_head(sys, "never-recorded").await)
        .finished()
        .expect("the run is not killed")
        .expect_err("nothing answers it");
    assert!(reason(error).contains("501"));
    assert_eq!(
        misses(&mut world),
        ["no recording for GET /repos/acme/shop/branches/never-recorded null"]
    );
}

#[test]
fn a_missing_token_is_reported_before_any_request() {
    let mut world = World::new(3);
    world.set_variable("GITHUB_REPOSITORY", "acme/shop");
    let github = github();
    let error = world
        .run(async |sys| github.branch_head(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect_err("no token");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert_eq!(
        error,
        ReleaseError::Setup {
            reason: "github: no token: set GITHUB_TOKEN or GH_TOKEN".to_owned()
        }
    );
}

/// A refusal of GitHub is urepo's or the world's failure, not the
/// caller's, so it exits 4 where a missing token exits 2.
#[test]
fn a_refusal_of_github_exits_4() {
    let error = ReleaseError::Forge {
        reason: "returned 500".to_owned(),
        status: None,
    };
    assert_eq!(error.exit_status(), ExitStatus::Failed);
}

#[test]
fn gh_token_serves_when_github_token_is_absent() {
    let mut world = replaying(fixture!("branch_head"));
    world.set_variable("GITHUB_TOKEN", "");
    world.set_variable("GH_TOKEN", TOKEN);
    let github = github();
    world
        .run(async |sys| github.branch_head(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the token of GH_TOKEN is sent");
}

#[test]
fn on_a_laptop_the_repository_comes_from_the_origin_remote() {
    let mut world = replaying(fixture!("branch_head"));
    world.set_variable("GITHUB_REPOSITORY", "");
    world.process(|invocation| {
        (invocation.command.program == "git"
            && invocation.command.arguments.ends_with(&[
                "remote".to_owned(),
                "get-url".to_owned(),
                "origin".to_owned(),
            ]))
        .then(|| Behaviour::exit(0).stdout("git@github.com:acme/shop.git\n"))
    });
    let github = github();
    world
        .run(async |sys| github.branch_head(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the repository is acme/shop");
}

#[test]
fn without_a_variable_or_a_remote_the_repository_is_unknown() {
    let mut world = world();
    world.set_variable("GITHUB_REPOSITORY", "");
    let github = github();
    let error = world
        .run(async |sys| github.branch_head(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect_err("no repository");
    assert!(setup(error).contains("set GITHUB_REPOSITORY"));
}

#[test]
fn a_repository_that_is_not_owner_and_name_is_refused() {
    let mut world = world();
    world.set_variable("GITHUB_REPOSITORY", "acme/shop/../../admin");
    let github = github();
    let error = world
        .run(async |sys| github.branch_head(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect_err("a path is not a repository");
    assert!(setup(error).contains("not written owner/name"));
}

#[test]
fn origin_remote_is_read_once_across_calls() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let mut world = replaying(fixture!("branch_head"));
    world.set_variable("GITHUB_REPOSITORY", "");
    let spawns = Arc::new(AtomicUsize::new(0));
    let count = Arc::clone(&spawns);
    world.process(move |invocation| {
        if invocation.command.program == "git"
            && invocation.command.arguments.ends_with(&[
                "remote".to_owned(),
                "get-url".to_owned(),
                "origin".to_owned(),
            ])
        {
            count.fetch_add(1, Ordering::SeqCst);
            Some(Behaviour::exit(0).stdout("git@github.com:acme/shop.git\n"))
        } else {
            None
        }
    });
    let github = github();
    world
        .run(async |sys| {
            let _ = github.branch_head(sys, "main").await;
            let _ = github.branch_head(sys, "main").await;
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(spawns.load(Ordering::SeqCst), 1);
}
