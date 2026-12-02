//! Each operation of the extension against the recorded exchanges: the
//! request it sends must be the recorded one, to the letter, and what it
//! returns is what the recorded response means.

use urepo_core::release::{
    Approval, DeploymentId, DeploymentRecord, DeploymentState, FileChange, GitHub, PullRequest,
    ReleaseInputs,
};
use urepo_sys::Timestamp;

use crate::support::github::{TOKEN, commit, github, sha};
use crate::support::replay::{assert_complete, first_request, fixture, replaying, sent};

fn at(text: &str) -> Timestamp {
    text.parse().expect("the test writes RFC 3339")
}

#[test]
fn the_records_of_an_environment_come_back_with_their_latest_state_across_pages() {
    let mut world = replaying(fixture!("deployment_records"));
    let github = github();
    let mut records = world
        .run(async |sys| github.deployment_records(sys, "prod:hub").await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    records.sort_by_key(|record| record.id);
    let expected = [
        // Its newest status is inactive, which GitHub sets by itself when a
        // later record succeeds: the state is the one before it.
        (1001, '1', DeploymentState::Success, "2026-11-30T09:10:00Z"),
        (1002, '2', DeploymentState::Failure, "2026-11-30T10:20:00Z"),
        (
            1003,
            '3',
            DeploymentState::InProgress,
            "2026-11-30T11:00:05Z",
        ),
    ];
    let expected: Vec<DeploymentRecord> = expected
        .into_iter()
        .map(|(id, digit, state, when)| DeploymentRecord {
            id: DeploymentId(id),
            environment: "prod:hub".to_owned(),
            commit: commit(&sha(digit)),
            state,
            updated: at(when),
        })
        .collect();
    assert_eq!(records, expected);
    assert_complete(&mut world);
}

#[test]
fn an_instance_has_its_own_environment_name_and_may_have_no_records() {
    let mut world = replaying(fixture!("deployment_records_empty"));
    let github = github();
    let records = world
        .run(async |sys| github.deployment_records(sys, "prod:portal:clinic-a").await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert!(records.is_empty());
    assert_complete(&mut world);
}

#[test]
fn a_record_is_created_in_progress_and_then_set_to_success_or_failure() {
    let mut world = replaying(fixture!("create_deployment"));
    let github = github();
    let target = commit(&sha('3'));
    world
        .run(async |sys| {
            let record = github
                .create_deployment_record(sys, "prod:hub", &target)
                .await?;
            assert_eq!(record, DeploymentId(1004));
            github
                .set_deployment_state(sys, record, DeploymentState::Success)
                .await?;
            github
                .set_deployment_state(sys, record, DeploymentState::Failure)
                .await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_complete(&mut world);
}

#[test]
fn the_head_of_a_branch_is_its_commit_and_a_slash_in_the_name_stays() {
    let mut world = replaying(fixture!("branch_head"));
    let github = github();
    let heads = world
        .run(async |sys| {
            (
                github.branch_head(sys, "main").await,
                github.branch_head(sys, "release/2026-12").await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(heads.0.expect("main"), commit(&sha('a')));
    assert_eq!(heads.1.expect("release"), commit(&sha('2')));
    assert_complete(&mut world);
}

#[test]
fn the_pull_request_has_its_authors_and_the_approvals_that_still_stand() {
    let mut world = replaying(fixture!("pull_request"));
    let github = github();
    let merged = commit(&sha('c'));
    let pull = world
        .run(async |sys| github.pull_request(sys, &merged).await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    // ann approved twice and her latest review counts; bob's approval was
    // dismissed; cy approved and then only commented, which changes nothing;
    // dee asked for changes.
    assert_eq!(
        pull,
        Some(PullRequest {
            number: 17,
            author: "carol".to_owned(),
            head: commit(&sha('a')),
            head_author: "dave".to_owned(),
            approvals: vec![
                Approval {
                    reviewer: "ann".to_owned(),
                    commit: commit(&sha('a')),
                },
                Approval {
                    reviewer: "cy".to_owned(),
                    commit: commit(&sha('b')),
                },
            ],
        })
    );
    assert_complete(&mut world);
}

#[test]
fn a_commit_that_came_from_no_merged_pull_request_has_none() {
    let mut world = replaying(fixture!("pull_request_absent"));
    let github = github();
    let (direct, unmerged) = (commit(&sha('1')), commit(&sha('2')));
    let answers = world
        .run(async |sys| {
            (
                github.pull_request(sys, &direct).await,
                github.pull_request(sys, &unmerged).await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(answers.0.expect("answers"), None);
    assert_eq!(answers.1.expect("answers"), None);
    assert_complete(&mut world);
}

#[test]
fn only_an_active_member_is_a_member_of_the_team() {
    let mut world = replaying(fixture!("team_member"));
    let github = github();
    let members = world
        .run(async |sys| {
            let mut answers = Vec::new();
            for account in ["ann", "bob", "cy"] {
                answers.push(
                    github
                        .team_member(sys, "acme/portal-owners", account)
                        .await
                        .expect("the recordings answer"),
                );
            }
            answers
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(members, [true, false, false]);
    assert_complete(&mut world);
}

#[test]
fn a_team_without_an_organization_is_refused_before_any_request() {
    let mut world = replaying(fixture!("team_member"));
    let github = github();
    let error = world
        .run(async |sys| github.team_member(sys, "portal-owners", "ann").await)
        .finished()
        .expect("the run is not killed")
        .expect_err("not organization/team");
    assert!(error.to_string().contains("organization/team"), "{error}");
    assert!(sent(&mut world).is_empty());
}

fn inputs(commit_digit: char, waiving: bool) -> ReleaseInputs {
    ReleaseInputs {
        project: "hub".parse().expect("a project"),
        environment: "prod".parse().expect("an environment"),
        commit: commit(&sha(commit_digit)),
        overrides: if waiving {
            vec![
                "after".parse().expect("a gate"),
                "window".parse().expect("a gate"),
            ]
        } else {
            Vec::new()
        },
        reason: waiving.then(|| "incident 42".to_owned()),
    }
}

#[test]
fn the_release_workflow_runs_on_the_default_branch_and_a_waiver_adds_two_inputs() {
    let mut world = replaying(fixture!("dispatch_release"));
    let github = github();
    let (plain, waiving) = (inputs('3', false), inputs('2', true));
    world
        .run(async |sys| {
            github.dispatch_release(sys, &plain).await?;
            github.dispatch_release(sys, &waiving).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_complete(&mut world);
}

fn change() -> FileChange {
    FileChange {
        branch: "urepo/release-hub-prod-3333333".to_owned(),
        base: "main".to_owned(),
        path: ".urepo/releases/prod/hub.toml".into(),
        content: format!("commit = \"{}\"\n", "3".repeat(4)),
        title: "Release hub to prod".to_owned(),
        body: "Sets hub in prod to 3333333.".to_owned(),
    }
}

#[test]
fn a_release_pull_request_changes_one_file_on_a_new_branch_and_returns_its_number() {
    let mut world = replaying(fixture!("open_pull_request"));
    let github = github();
    let change = change();
    let number = world
        .run(async |sys| github.open_pull_request(sys, &change).await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_eq!(number, 42);
    assert_complete(&mut world);
}

#[test]
fn a_file_that_the_branch_lacks_is_created_without_a_blob_to_replace() {
    let mut world = replaying(fixture!("open_pull_request_new_file"));
    let github = github();
    let change = change();
    let number = world
        .run(async |sys| github.open_pull_request(sys, &change).await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_eq!(number, 42);
    assert_complete(&mut world);
}

#[test]
fn every_request_carries_the_token_the_version_and_a_user_agent() {
    let mut world = replaying(fixture!("branch_head"));
    let github = github();
    world
        .run(async |sys| github.branch_head(sys, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    let request = first_request(&mut world);
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    };
    assert_eq!(header("Authorization"), Some(&*format!("Bearer {TOKEN}")));
    assert_eq!(header("X-GitHub-Api-Version"), Some("2022-11-28"));
    assert_eq!(header("Accept"), Some("application/vnd.github+json"));
    assert_eq!(header("User-Agent"), Some("urepo"));
}
