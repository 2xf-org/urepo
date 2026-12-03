//! Each operation of the extension against the recorded exchanges: the
//! request it sends must be the recorded one, to the letter, and what it
//! returns is what the recorded response means.

use urepo_core::release::{
    ACTIONS_ACCOUNT, Action, DeploymentId, DeploymentRecord, DeploymentState, GitHub,
    ReleaseInputs, ReleaseRun,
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
        action: Action::Request,
        project: "hub".parse().expect("a project"),
        with: Vec::new(),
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

#[test]
fn release_records_come_back_with_their_creator_and_a_payload_that_is_no_record_reads_as_none() {
    let mut world = replaying(fixture!("release_records"));
    let github = github();
    let mut records = world
        .run(async |sys| github.release_records(sys, "prod:hub").await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    records.sort_by_key(|record| record.id);
    assert_eq!(records.len(), 3);
    assert_eq!(records[0].creator, "mallory");
    assert_eq!(records[0].record, None);
    let request = records[1].record.as_ref().expect("a request");
    assert_eq!(records[1].creator, ACTIONS_ACCOUNT);
    assert_eq!(records[1].created, at("2026-12-01T08:00:05Z"));
    assert_eq!(request.action, Action::Request);
    assert_eq!((request.run, request.actor.as_str()), (77, "mara"));
    let approval = records[2].record.as_ref().expect("an approval");
    assert_eq!(approval.action, Action::Approve);
    assert_eq!(approval.request, Some(77));
    assert_complete(&mut world);
}

#[test]
fn a_release_record_is_a_deployment_with_its_action_as_the_task_and_itself_as_the_payload() {
    let mut world = replaying(fixture!("create_release_record"));
    let github = github();
    let record = urepo_core::release::Record {
        action: Action::Request,
        project: "hub".parse().expect("a project"),
        with: Vec::new(),
        member: "hub".parse().expect("a project"),
        environment: "prod".parse().expect("an environment"),
        commit: commit(&sha('5')),
        overrides: vec!["window".parse().expect("a gate")],
        reason: Some("incident 42".to_owned()),
        actor: "mara".to_owned(),
        run: 77,
        request: None,
    };
    let id = world
        .run(async |sys| github.create_release_record(sys, "prod:hub", &record).await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_eq!(id, DeploymentId(2001));
    assert_complete(&mut world);
}

#[test]
fn a_run_of_the_release_workflow_comes_back_and_any_other_run_is_none() {
    let mut world = replaying(fixture!("release_run"));
    let github = github();
    let (release, other, missing) = world
        .run(async |sys| {
            (
                github.release_run(sys, 77).await,
                github.release_run(sys, 80).await,
                github.release_run(sys, 81).await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(
        release.expect("the recordings answer"),
        Some(ReleaseRun {
            id: 77,
            branch: "main".to_owned(),
            event: "workflow_dispatch".to_owned(),
            actor: "mara".to_owned(),
            name: format!("request hub@prod {} override window", sha('5')),
            created: at("2026-12-01T08:00:00Z"),
            updated: at("2026-12-01T08:03:10Z"),
            completed: true,
        })
    );
    assert_eq!(other.expect("the recordings answer"), None);
    assert_eq!(missing.expect("the recordings answer"), None);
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
