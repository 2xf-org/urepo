//! Whole releases through the real client, against the simulated GitHub.

use serde_json::json;
use urepo_core::model::{DryRun, EnvironmentName, Gate, ProjectName, ReleaseAddress};
use urepo_core::release::{Ask, Forge, ReleaseError, ReleaseState, Scope, Waiver};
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
                let success = ReleaseState::Success;
                let before = github.live_commit(sys, &prod, &hub).await?;
                github
                    .record_release(sys, &prod, &hub, &first, None, success)
                    .await?;
                github
                    .record_release(sys, &prod, &hub, &second, None, success)
                    .await?;
                github
                    .record_release(sys, &prod, &portal, &first, None, success)
                    .await?;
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

/// A run that applies other releases too can end failed or cancelled after
/// its own release went live, so its conclusion does not matter.
#[test]
fn the_newest_request_is_a_dispatched_run_on_main_whatever_its_conclusion() {
    let mut service = repository().with_page_size(2);
    let named = |digit: char| format!("release hub@prod {}", sha(digit));
    service.run(run(70, named('a'), "main", Some("success")));
    service.run(run(
        71,
        format!("{} override after because qa is down", named('b')),
        "main",
        Some("cancelled"),
    ));
    let mut other = run(72, named('c'), "main", Some("success"));
    other.workflow = "check.yml".to_owned();
    service.run(other);
    service.run(run(73, named('c'), "feature", None));
    let mut pushed = run(74, named('c'), "main", Some("success"));
    pushed.event = "push".to_owned();
    service.run(pushed);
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
    assert_eq!(found.id, 71);
    assert_eq!(found.actor, "person71");
    assert_eq!(found.head, commit(&sha('c')));
    assert_eq!(found.ask.commit, Some(commit(&sha('b'))));
    assert_eq!(
        found.ask.waiver,
        Some(Waiver {
            gate: Gate::After,
            reason: "qa is down".to_owned()
        })
    );
}

/// A failed attempt is a deployment with the status *failure* that names its
/// request: the releases of its commit show it, and what is live stays.
#[test]
fn a_failed_attempt_is_recorded_beside_what_is_live_on_every_seed() {
    sim::check(|world| {
        github::caller(world);
        github::serve(world, repository());
        let github = github();
        let (first, second) = (commit(&sha('a')), commit(&sha('b')));
        let (prod, hub) = (environment("prod"), project("hub"));
        let (live, attempts) = world
            .run(async |sys| {
                github
                    .record_release(sys, &prod, &hub, &first, Some(70), ReleaseState::Success)
                    .await?;
                github
                    .record_release(sys, &prod, &hub, &second, Some(71), ReleaseState::Failure)
                    .await?;
                let live = github.live_commit(sys, &prod, &hub).await?;
                let attempts = github.releases(sys, &prod, &hub, Some(&second)).await?;
                Ok::<_, ReleaseError>((live, attempts))
            })
            .finished()
            .expect("the run is not killed")
            .expect("the simulated GitHub answers");
        assert_eq!(live, Some(first));
        let attempts: Vec<_> = attempts
            .into_iter()
            .map(|attempt| (attempt.commit, attempt.state, attempt.request))
            .collect();
        assert_eq!(
            attempts,
            [(second, Some(ReleaseState::Failure), Some(71))],
            "only the deployments of the commit"
        );
    });
}

#[test]
fn a_release_dispatch_reaches_the_workflow_and_an_undeclared_input_is_refused() {
    let mut world = served(repository(), 6);
    let github = github();
    let inputs = |waiving: bool| Ask {
        scope: Scope::parse("hub@prod").expect("a scope"),
        commit: Some(commit(&sha('b'))),
        waiver: waiving.then(|| Waiver {
            gate: Gate::After,
            reason: "incident".to_owned(),
        }),
    };
    let (plain, waiving) = (inputs(false), inputs(true));
    let (sent, refused) = world
        .run(async |sys| {
            (
                github.request(sys, "main", &plain, DryRun::Off).await,
                github.request(sys, "main", &waiving, DryRun::Off).await,
            )
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(
        sent.expect("dispatched"),
        format!("release hub@prod {}", sha('b'))
    );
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
    assert!(!dispatch.inputs.contains_key("override"));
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
        .run(async |sys| {
            github
                .record_release(sys, &prod, &hub, &target, None, ReleaseState::Success)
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
