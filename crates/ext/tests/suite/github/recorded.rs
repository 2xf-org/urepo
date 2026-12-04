//! Each operation of the extension against the recorded exchanges: the
//! request it sends must be the recorded one, to the letter, and what it
//! returns is what the recorded response means.

use urepo_core::model::{DryRun, EnvironmentName, Gate, ProjectName, ReleaseAddress};
use urepo_core::release::{Ask, Forge, PastRelease, ReleaseState, Request, Scope, Waiver};
use urepo_sys::Timestamp;

use crate::support::github::{TOKEN, commit, github, sha};
use crate::support::replay::{assert_complete, first_request, fixture, replaying, sent};

fn at(text: &str) -> Timestamp {
    text.parse().expect("the test writes RFC 3339")
}

fn hub() -> ProjectName {
    "hub".parse().expect("a project")
}

fn environment(name: &str) -> EnvironmentName {
    name.parse().expect("an environment")
}

/// The newest deployment whose newest status is a success is live: a
/// failure and a success made inactive since are passed over, on to the
/// next page.
#[test]
fn the_live_commit_is_the_newest_deployment_whose_newest_status_is_a_success() {
    let mut world = replaying(fixture!("live_commit"));
    let github = github();
    let (prod, qa) = (environment("prod"), environment("qa"));
    let lives = world
        .run(async |sys| {
            let prod = github.live_commit(sys, &prod, &hub()).await?;
            let qa = github.live_commit(sys, &qa, &hub()).await?;
            Ok::<_, urepo_core::release::ReleaseError>((prod, qa))
        })
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_eq!(lives, (Some(commit(&sha('1'))), None));
    let order: Vec<String> = sent(&mut world)
        .into_iter()
        .map(|request| request.split('?').next().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(
        order,
        [
            "GET /repos/acme/shop/deployments",
            "GET /repos/acme/shop/deployments/1003/statuses",
            "GET /repos/acme/shop/deployments/1002/statuses",
            "GET /repos/acme/shop/deployments",
            "GET /repos/acme/shop/deployments/1001/statuses",
            "GET /repos/acme/shop/deployments",
        ],
        "each deployment's statuses are read in turn, and the next page only when needed"
    );
    assert_complete(&mut world);
}

/// Each release has the state of its newest status, *success* or
/// *failure*, and the run of the request its payload names.
#[test]
fn the_releases_of_a_project_come_back_newest_first_across_pages() {
    let mut world = replaying(fixture!("releases"));
    let github = github();
    let prod = environment("prod");
    let releases = world
        .run(async |sys| github.releases(sys, &prod, &hub(), None).await)
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    let expected: Vec<PastRelease> = [
        (
            1003,
            '3',
            "2026-11-30T11:00:00Z",
            Some(ReleaseState::Failure),
            Some(4182),
        ),
        (
            1002,
            '2',
            "2026-11-30T10:00:00Z",
            Some(ReleaseState::Success),
            Some(4181),
        ),
        (1001, '1', "2026-11-30T09:00:00Z", None, None),
    ]
    .into_iter()
    .map(|(id, digit, when, state, request)| PastRelease {
        id,
        commit: commit(&sha(digit)),
        created: at(when),
        state,
        request,
    })
    .collect();
    assert_eq!(releases, expected);
    assert_complete(&mut world);
}

/// A release is recorded on the environment's own name, with the project in
/// the task, the request's run in the payload, and a success that leaves the
/// other projects' deployments alone.
#[test]
fn a_release_is_a_deployment_of_the_environment_with_the_project_as_its_task() {
    let mut world = replaying(fixture!("record_release"));
    let github = github();
    let (prod, target) = (environment("prod"), commit(&sha('3')));
    world
        .run(async |sys| {
            github
                .record_release(
                    sys,
                    &prod,
                    &hub(),
                    &target,
                    Some(4182),
                    ReleaseState::Success,
                )
                .await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_complete(&mut world);
}

/// Runs for another environment, for another project and with another name
/// are passed over; the cancelled run that waives `after` is the request.
#[test]
fn the_newest_request_is_the_newest_run_on_main_that_asks_for_it_whatever_its_conclusion() {
    let mut world = replaying(fixture!("newest_request"));
    let github = github();
    let address: ReleaseAddress = "hub@prod".parse().expect("an address");
    let (found, none) = world
        .run(async |sys| {
            let found = github.newest_request(sys, &address, "main").await?;
            let none = github.newest_request(sys, &address, "main").await?;
            Ok::<_, urepo_core::release::ReleaseError>((found, none))
        })
        .finished()
        .expect("the run is not killed")
        .expect("the recordings answer");
    assert_eq!(
        found,
        Some(Request {
            ask: Ask {
                scope: Scope::of(&address),
                commit: Some(commit(&sha('3'))),
                waiver: Some(Waiver {
                    gate: Gate::After,
                    reason: "qa is down".to_owned(),
                }),
            },
            actor: "mara".to_owned(),
            id: 4182,
            created: "2026-11-30T12:00:00Z".parse().expect("a time"),
            head: commit(&sha('9')),
        })
    );
    assert_eq!(none, None);
    assert_complete(&mut world);
}

fn inputs(commit_digit: char, waiving: bool) -> Ask {
    Ask {
        scope: Scope::parse("hub@prod").expect("a scope"),
        commit: Some(commit(&sha(commit_digit))),
        waiver: waiving.then(|| Waiver {
            gate: Gate::After,
            reason: "incident 42".to_owned(),
        }),
    }
}

#[test]
fn the_release_workflow_runs_on_the_main_branch_and_a_waiver_adds_its_reason() {
    let mut world = replaying(fixture!("dispatch_release"));
    let github = github();
    let (plain, waiving) = (inputs('3', false), inputs('2', true));
    world
        .run(async |sys| {
            github.request(sys, "main", &plain, DryRun::Off).await?;
            github.request(sys, "main", &waiving, DryRun::On).await?;
            github.request(sys, "main", &waiving, DryRun::Off).await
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
