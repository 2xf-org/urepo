//! Whole releases through the real client, against the simulated GitHub.

use serde_json::json;
use urepo_core::ci::PullRequestComment;
use urepo_core::model::{EnvironmentName, Gate, ProjectName, ReleaseAddress};
use urepo_core::release::{GitHub, ReleaseError, ReleaseInputs, Waiver};
use urepo_sys::sim::{self, World};
use urepo_sys::{Method, Timestamp};

use crate::support::github::{self, PREFIX, TOKEN, commit, github, sha};
use crate::support::github_sim::{GitHub as SimulatedGitHub, GitHubRun};

fn repository() -> SimulatedGitHub {
    let mut service = SimulatedGitHub::new("acme/shop", TOKEN);
    service.commit(sha('a'), "ann");
    service.commit(sha('b'), "bob");
    service.commit(sha('c'), "cy");
    service.branch("main", sha('c'));
    service.workflow("release.yml", ["project", "environment", "commit"]);
    service
}

fn served(service: SimulatedGitHub, seed: u64) -> World {
    let mut world = World::new(seed);
    github::caller(&mut world);
    github::serve(&mut world, service);
    world
}

fn project(name: &str) -> ProjectName {
    name.parse().expect("a project")
}

fn environment(name: &str) -> EnvironmentName {
    name.parse().expect("an environment")
}

/// The newest recorded release is live; a newer deployment that someone
/// else set to failure is passed over, and a release of another project in
/// the same environment hides no earlier success.
#[test]
fn a_recorded_release_is_live_and_another_projects_release_hides_nothing_on_every_seed() {
    sim::check(|world| {
        github::caller(world);
        let mut service = repository();
        service.deployment_by(
            "mallory",
            "prod",
            &sha('c'),
            "urepo:hub",
            json!({}),
            Timestamp::default(),
        );
        github::serve(world, service);
        let github = github();
        let (first, second) = (commit(&sha('a')), commit(&sha('b')));
        let (prod, hub, portal) = (environment("prod"), project("hub"), project("portal"));
        let lives = world
            .run(async |sys| {
                let before = github.live_commit(sys, &prod, &hub).await?;
                github.record_release(sys, &prod, &hub, &first).await?;
                github.record_release(sys, &prod, &hub, &second).await?;
                github.record_release(sys, &prod, &portal, &first).await?;
                let hub_live = github.live_commit(sys, &prod, &hub).await?;
                let portal_live = github.live_commit(sys, &prod, &portal).await?;
                let qa = github.live_commit(sys, &environment("qa"), &hub).await?;
                Ok::<_, ReleaseError>((before, hub_live, portal_live, qa))
            })
            .finished()
            .expect("the run is not killed")
            .expect("the simulated GitHub answers");
        assert_eq!(lives, (None, Some(second), Some(first), None));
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
    });
}

fn run(id: u64, name: String, branch: &str, conclusion: Option<&str>) -> GitHubRun {
    GitHubRun {
        id,
        workflow: "release.yml".to_owned(),
        branch: branch.to_owned(),
        event: "workflow_dispatch".to_owned(),
        actor: format!("person{id}"),
        name,
        conclusion: conclusion.map(str::to_owned),
    }
}

#[test]
fn the_newest_request_is_a_dispatched_run_on_main_that_did_not_fail() {
    let mut service = repository().with_page_size(2);
    let named = |digit: char| format!("release hub@prod {}", sha(digit));
    service.run(run(70, named('a'), "main", Some("success")));
    service.run(run(
        71,
        format!("{} override after because qa is down", named('b')),
        "main",
        Some("success"),
    ));
    let mut other = run(72, named('c'), "main", Some("success"));
    other.workflow = "check.yml".to_owned();
    service.run(other);
    service.run(run(73, named('c'), "feature", None));
    service.run(run(74, named('c'), "main", Some("failure")));
    service.run(run(
        75,
        "release portal@prod ".to_owned() + &sha('c'),
        "main",
        None,
    ));
    let mut world = served(service, 5);
    let github = github();
    let address: ReleaseAddress = "hub@prod".parse().expect("an address");
    let found = world
        .run(async |sys| github.newest_request(sys, &address, "main").await)
        .finished()
        .expect("the run is not killed")
        .expect("the simulated GitHub answers")
        .expect("a request");
    assert_eq!(found.run, 71);
    assert_eq!(found.actor, "person71");
    assert_eq!(found.inputs.commit, commit(&sha('b')));
    assert_eq!(
        found.inputs.waiver,
        Some(Waiver {
            gate: Gate::After,
            reason: "qa is down".to_owned()
        })
    );
}

#[test]
fn a_release_dispatch_reaches_the_workflow_and_an_undeclared_input_is_refused() {
    let mut world = served(repository(), 6);
    let github = github();
    let inputs = |waiving: bool| ReleaseInputs {
        address: "hub@prod".parse().expect("an address"),
        commit: commit(&sha('b')),
        waiver: waiving.then(|| Waiver {
            gate: Gate::After,
            reason: "incident".to_owned(),
        }),
    };
    let (plain, waiving) = (inputs(false), inputs(true));
    let (sent, refused) = world
        .run(async |sys| {
            (
                github.dispatch_release(sys, "main", &plain).await,
                github.dispatch_release(sys, "main", &waiving).await,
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
    assert_eq!(dispatch.inputs["environment"], "prod");
    assert_eq!(dispatch.inputs["commit"], sha('b'));
}

#[test]
fn the_comment_of_a_pull_request_is_created_once_and_then_edited() {
    let mut service = repository();
    service.open_pull_request(7);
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
    service.open_pull_request(7);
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
    let (prod, hub) = (environment("prod"), project("hub"));
    let error = world
        .run(async |sys| github.record_release(sys, &prod, &hub, &target).await)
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
