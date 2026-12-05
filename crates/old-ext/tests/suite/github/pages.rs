//! Lists that GitHub pages, and a `Link` that must not be followed.

use urepo_old_core::model::{EnvironmentName, ProjectName};
use urepo_old_core::release::{Forge, ReleaseState};
use urepo_sys::{Request, Response, Timestamp};

use crate::support::github::{API, PREFIX, TOKEN, commit, github, sha, world};
use crate::support::github_sim::GitHub as SimulatedGitHub;

fn prod() -> EnvironmentName {
    "prod".parse().expect("an environment")
}

fn hub() -> ProjectName {
    "hub".parse().expect("a project")
}

#[test]
fn every_page_of_a_long_list_is_read() {
    let mut service = SimulatedGitHub::new("acme/shop", TOKEN).with_page_size(2);
    service.commit(sha('1'), "ann");
    service.branch("main", sha('1'));
    let mut world = world();
    world.serve(PREFIX, service);
    let github = github();
    let target = commit(&sha('1'));
    let records = world
        .run(async |sys| {
            for _ in 0..5 {
                github
                    .record_release(sys, &prod(), &hub(), &target, None, ReleaseState::Success)
                    .await?;
            }
            github.releases(sys, &prod(), &hub(), None).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the simulated GitHub answers");
    let mut ids: Vec<u64> = records.iter().map(|record| record.id).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 5, "five records, each once");
    let sent = |path: &str| {
        world
            .trace()
            .steps()
            .iter()
            .filter(|step| {
                let step = step.to_string();
                step.contains("http GET") && step.contains(path)
            })
            .count()
    };
    assert_eq!(sent("/deployments?"), 3, "three pages of deployments");
    assert_eq!(sent("/statuses?"), 5, "the statuses of each deployment");
}

#[test]
fn a_next_page_outside_the_api_is_not_followed_with_the_token() {
    let mut world = world();
    world.serve(PREFIX, |_: &Request, _: Timestamp| Response {
        status: 200,
        headers: vec![(
            "link".to_owned(),
            "<https://elsewhere.test/steal?page=2>; rel=\"next\"".to_owned(),
        )],
        body: b"[]".to_vec(),
    });
    let github = github();
    let error = world
        .run(async |sys| github.releases(sys, &prod(), &hub(), None).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("the link leaves the API");
    assert!(error.to_string().contains("outside the API"), "{error}");
}

#[test]
fn a_next_page_that_repeats_the_page_ends_the_loop_with_an_error() {
    let mut world = world();
    world.serve(PREFIX, |request: &Request, _: Timestamp| Response {
        status: 200,
        headers: vec![(
            "link".to_owned(),
            format!("<{}>; rel=\"next\"", request.url),
        )],
        body: b"[]".to_vec(),
    });
    let github = github();
    let error = world
        .run(async |sys| github.releases(sys, &prod(), &hub(), None).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("the link loops");
    assert!(
        error.to_string().contains("the page it just returned"),
        "{error}"
    );
}

#[test]
fn a_next_page_sharing_only_a_host_prefix_is_not_followed() {
    let mut world = world();
    world.serve(PREFIX, |_: &Request, _: Timestamp| Response {
        status: 200,
        headers: vec![(
            "link".to_owned(),
            format!("<{API}.evil/steal?page=2>; rel=\"next\""),
        )],
        body: b"[]".to_vec(),
    });
    let github = github();
    let error = world
        .run(async |sys| github.releases(sys, &prod(), &hub(), None).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("the spoofed host leaves the API");
    assert!(error.to_string().contains("outside the API"), "{error}");
}

#[test]
fn a_two_page_link_cycle_ends_with_an_error() {
    let mut world = world();
    world.serve(PREFIX, |request: &Request, _: Timestamp| {
        let next = if request.url.contains("page=2") {
            format!("{API}/repos/acme/shop/deployments?environment=prod%3Ahub&per_page=100")
        } else {
            format!("{API}/repos/acme/shop/deployments?page=2")
        };
        Response {
            status: 200,
            headers: vec![("link".to_owned(), format!("<{next}>; rel=\"next\""))],
            body: b"[]".to_vec(),
        }
    });
    let github = github();
    let error = world
        .run(async |sys| github.releases(sys, &prod(), &hub(), None).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("the two-page cycle must abort");
    assert!(error.to_string().contains("already returned"), "{error}");
}
