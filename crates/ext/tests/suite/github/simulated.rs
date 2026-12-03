//! Whole releases through the real client, against the simulated GitHub.

use std::path::PathBuf;

use urepo_core::ci::PullRequestComment;
use urepo_core::release;
use urepo_core::release::{
    Approval, DeploymentState, FileChange, GitHub, PullRequest, ReleaseError, ReleaseInputs,
};
use urepo_sys::sim::{self, World};
use urepo_sys::{Method, Timestamp};

use crate::support::github::{self, PREFIX, TOKEN, commit, github, sha};
use crate::support::github_sim::GitHub as SimulatedGitHub;

fn repository() -> SimulatedGitHub {
    let mut service = SimulatedGitHub::new("acme/shop", TOKEN);
    service.commit(sha('a'), "ann");
    service.commit(sha('b'), "bob");
    service.commit(sha('c'), "cy");
    service.branch("main", sha('c'));
    service.file(
        "main",
        ".urepo/releases/prod/hub.toml",
        "commit = \"aaaa\"\n",
    );
    service.workflow("release.yml", ["project", "environment", "commit"]);
    service
}

fn served(service: SimulatedGitHub, seed: u64) -> World {
    let mut world = World::new(seed);
    github::caller(&mut world);
    github::serve(&mut world, service);
    world
}

#[test]
fn a_release_writes_its_record_and_the_newest_success_is_live_on_every_seed() {
    sim::check(|world| {
        github::caller(world);
        github::serve(world, repository());
        let github = github();
        let (first, second, third) = (commit(&sha('a')), commit(&sha('b')), commit(&sha('c')));
        let outcome = world
            .run(async |sys| {
                let head = github.branch_head(sys, "main").await?;
                assert_eq!(head, third);

                let one = github
                    .create_deployment_record(sys, "prod:hub", &first)
                    .await?;
                let during = github.deployment_records(sys, "prod:hub").await?;
                assert_eq!(
                    release::live_commit(&during),
                    None,
                    "in progress is not live"
                );
                github
                    .set_deployment_state(sys, one, DeploymentState::Success)
                    .await?;

                let two = github
                    .create_deployment_record(sys, "prod:hub", &second)
                    .await?;
                github
                    .set_deployment_state(sys, two, DeploymentState::Success)
                    .await?;
                let three = github
                    .create_deployment_record(sys, "prod:hub", &third)
                    .await?;
                github
                    .set_deployment_state(sys, three, DeploymentState::Failure)
                    .await?;
                let other = github
                    .create_deployment_record(sys, "prod:hub:clinic-a", &first)
                    .await?;
                github
                    .set_deployment_state(sys, other, DeploymentState::Success)
                    .await?;

                let records = github.deployment_records(sys, "prod:hub").await?;
                Ok::<_, ReleaseError>(records)
            })
            .finished()
            .expect("the run is not killed")
            .expect("the simulated GitHub answers");
        assert_eq!(outcome.len(), 3, "the instance's record has its own name");
        assert_eq!(release::live_commit(&outcome), Some(&second));
        let service = world
            .service_mut::<SimulatedGitHub>(PREFIX)
            .expect("served");
        for deployment in service.deployments() {
            assert!(
                deployment
                    .statuses
                    .iter()
                    .all(|status| status.state != "inactive"),
                "the client keeps GitHub from hiding earlier successes"
            );
        }
        assert!(
            outcome
                .iter()
                .all(|record| record.updated > Timestamp::default())
        );
    });
}

#[test]
fn the_pull_request_of_a_commit_has_its_reviews_and_authors() {
    let mut service = repository();
    service.commit(sha('d'), "dave");
    service.open_pull_request(7, "carol", "feature", sha('d'));
    service.review(7, "ann", "APPROVED", sha('a'));
    service.review(7, "ann", "APPROVED", sha('d'));
    service.review(7, "bob", "CHANGES_REQUESTED", sha('d'));
    service.merge(7, sha('c'), Timestamp::default());
    service.team_member("acme/owners", "ann");
    let mut world = served(service, 4);
    let github = github();
    let merged = commit(&sha('c'));
    let (pull, direct, member, stranger) = world
        .run(async |sys| {
            (
                github.pull_request(sys, &merged).await,
                github.pull_request(sys, &commit(&sha('a'))).await,
                github.team_member(sys, "acme/owners", "ann").await,
                github.team_member(sys, "acme/owners", "bob").await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(
        pull.expect("answers"),
        Some(PullRequest {
            number: 7,
            author: "carol".to_owned(),
            head: commit(&sha('d')),
            head_author: "dave".to_owned(),
            approvals: vec![Approval {
                reviewer: "ann".to_owned(),
                commit: commit(&sha('d')),
            }],
        })
    );
    assert_eq!(direct.expect("answers"), None);
    assert!(member.expect("answers"));
    assert!(!stranger.expect("answers"));
}

fn change(branch: &str) -> FileChange {
    FileChange {
        branch: branch.to_owned(),
        base: "main".to_owned(),
        path: PathBuf::from(".urepo/releases/prod/hub.toml"),
        content: "commit = \"bbbb\"\n".to_owned(),
        title: "Release hub to prod".to_owned(),
        body: "Sets hub in prod to bbbb.".to_owned(),
    }
}

#[test]
fn a_release_pull_request_has_one_file_changed_and_a_second_try_is_refused() {
    let mut world = served(repository(), 5);
    let github = github();
    let (first, again) = (
        change("urepo/release-hub-prod-bbbb"),
        change("urepo/release-hub-prod-bbbb"),
    );
    let (number, repeated) = world
        .run(async |sys| {
            (
                github.open_pull_request(sys, &first).await,
                github.open_pull_request(sys, &again).await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(number.expect("opened"), 1);
    let error = repeated.expect_err("the branch exists");
    assert!(error.to_string().contains("422"), "{error}");
    assert!(
        error.to_string().contains("Reference already exists"),
        "{error}"
    );
    let service = world
        .service_mut::<SimulatedGitHub>(PREFIX)
        .expect("served");
    assert_eq!(
        service.read_file(
            "urepo/release-hub-prod-bbbb",
            ".urepo/releases/prod/hub.toml"
        ),
        Some("commit = \"bbbb\"\n")
    );
    assert_eq!(
        service.read_file("main", ".urepo/releases/prod/hub.toml"),
        Some("commit = \"aaaa\"\n"),
        "the base branch is untouched"
    );
    let pull = &service.pull_requests()[0];
    assert_eq!(
        (pull.title.as_str(), pull.base.as_str()),
        ("Release hub to prod", "main")
    );
    assert_eq!(pull.author, "urepo[bot]");
}

#[test]
fn a_release_dispatch_reaches_the_workflow_and_an_undeclared_input_is_refused() {
    let mut world = served(repository(), 6);
    let github = github();
    let inputs = |waiving: bool| ReleaseInputs {
        project: "hub".parse().expect("a project"),
        environment: "prod".parse().expect("an environment"),
        commit: commit(&sha('b')),
        overrides: if waiving {
            vec!["window".parse().expect("a gate")]
        } else {
            Vec::new()
        },
        reason: waiving.then(|| "incident".to_owned()),
    };
    let (plain, waiving) = (inputs(false), inputs(true));
    let (sent, refused) = world
        .run(async |sys| {
            (
                github.dispatch_release(sys, &plain).await,
                github.dispatch_release(sys, &waiving).await,
            )
        })
        .finished()
        .expect("the run is not killed");
    sent.expect("dispatched");
    let error = refused.expect_err("the workflow does not declare override");
    assert!(error.to_string().contains("Unexpected inputs"), "{error}");
    let service = world
        .service_mut::<SimulatedGitHub>(PREFIX)
        .expect("served");
    assert_eq!(service.dispatches().len(), 1);
    let dispatch = &service.dispatches()[0];
    assert_eq!(dispatch.branch, "main");
    assert_eq!(dispatch.inputs["project"], "hub");
    assert_eq!(dispatch.inputs["commit"], sha('b'));
}

#[test]
fn the_comment_of_a_pull_request_is_created_once_and_then_edited() {
    let mut service = repository();
    service.commit(sha('d'), "dave");
    service.open_pull_request(7, "carol", "feature", sha('d'));
    let mut world = served(service, 8);
    let github = github();
    world
        .run(async |sys| github.keep(sys, 7, "ci-result", "9 of 12 current").await)
        .finished()
        .expect("the run is not killed")
        .expect("created");
    let first_id = {
        let service = world
            .service_mut::<SimulatedGitHub>(PREFIX)
            .expect("served");
        assert_eq!(service.comments().len(), 1);
        service.comments()[0].id
    };
    world
        .run(async |sys| {
            github.keep(sys, 7, "ci-result", "12 of 12 current").await?;
            github.keep(sys, 7, "other", "something else").await
        })
        .finished()
        .expect("the run is not killed")
        .expect("updated and created");
    let service = world
        .service_mut::<SimulatedGitHub>(PREFIX)
        .expect("served");
    let comments = service.comments();
    assert_eq!(comments.len(), 2);
    assert_eq!(comments[0].id, first_id);
    assert_ne!(comments[1].id, first_id);
    let bodies: Vec<&str> = comments
        .iter()
        .map(|comment| comment.body.as_str())
        .collect();
    assert_eq!(
        bodies,
        [
            "<!-- urepo:ci-result -->\n12 of 12 current",
            "<!-- urepo:other -->\nsomething else"
        ]
    );
}

#[test]
fn a_comment_the_token_may_not_edit_gets_a_new_one_after_it() {
    let mut service = repository();
    service.commit(sha('d'), "dave");
    service.open_pull_request(7, "carol", "feature", sha('d'));
    let mut world = served(service, 8);
    let github = github();
    world
        .run(async |sys| github.keep(sys, 7, "ci-result", "a person's run").await)
        .finished()
        .expect("the run is not killed")
        .expect("created");
    world
        .service_mut::<SimulatedGitHub>(PREFIX)
        .expect("served")
        .deny(Method::Patch, "/repos/acme/shop/issues/comments");
    world
        .run(async |sys| github.keep(sys, 7, "ci-result", "the workflow's run").await)
        .finished()
        .expect("the run is not killed")
        .expect("added after the one it may not edit");
    let service = world
        .service_mut::<SimulatedGitHub>(PREFIX)
        .expect("served");
    let bodies: Vec<&str> = service
        .comments()
        .iter()
        .map(|comment| comment.body.as_str())
        .collect();
    assert_eq!(
        bodies,
        [
            "<!-- urepo:ci-result -->\na person's run",
            "<!-- urepo:ci-result -->\nthe workflow's run"
        ]
    );
}

#[test]
fn an_app_without_a_permission_is_told_which_one() {
    let mut service = repository();
    service.deny(Method::Post, "/repos/acme/shop/deployments");
    let mut world = served(service, 9);
    let github = github();
    let target = commit(&sha('a'));
    let error = world
        .run(async |sys| {
            github
                .create_deployment_record(sys, "prod:hub", &target)
                .await
        })
        .finished()
        .expect("the run is not killed")
        .expect_err("denied");
    let text = error.to_string();
    assert!(text.contains("permission `deployments: write`"), "{text}");
    assert!(text.contains("POST /repos/acme/shop/deployments"), "{text}");
}

#[test]
fn the_wrong_token_is_a_401_that_never_prints_it() {
    let mut world = served(repository(), 10);
    world.set_variable("GITHUB_TOKEN", "ghs_wrong_value");
    let github = github();
    let error = world
        .run(async |sys| github.branch_head(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect_err("rejected");
    let text = error.to_string();
    assert!(text.contains("401"), "{text}");
    assert!(!text.contains("ghs_wrong_value"));
    assert!(!world.trace().to_string().contains("ghs_wrong_value"));
}

#[test]
fn the_comment_marker_must_be_plain() {
    let mut world = served(repository(), 12);
    let github = github();
    let error = world
        .run(async |sys| github.keep(sys, 1, "a --> b", "x").await)
        .finished()
        .expect("the run is not killed")
        .expect_err("a marker that could close the comment");
    assert!(
        error.to_string().contains("letters, digits and hyphens"),
        "{error}"
    );
}
