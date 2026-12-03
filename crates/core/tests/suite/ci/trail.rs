//! The check workflow with the remote store turned off
//! (`UREPO_STORE_REMOTE=off`), which keeps its trail in `.urepo/local/trail`.

use urepo_core::ci::CheckFailure;
use urepo_core::run::RunOutcome;
use urepo_core::store::WorkspaceStore;
use urepo_core::{ExitStatus, Fault};
use urepo_sys::sim::{self, World};

use crate::support::store;
use crate::support::workflow::{self, Branch, FakeComments};
use crate::support::world;

/// The trail in the workspace at `/work`.
const TRAIL: &str = "/work/.urepo/local/trail";

/// Where the trail of run 100, attempt 1, lands.
const ATTEMPT: &str = "/work/.urepo/local/trail/v1/ci/100/1";

/// A pull request runner with a remote store in `[store]` and credentials
/// for it, and the remote store turned off.
fn without_store(world: &mut World) {
    *world = workflow::machine(world.seed(), Branch::PullRequest);
    world.set_variable("UREPO_STORE_REMOTE", "off");
}

/// The calls of every run of `world` that reached the network.
fn requests(world: &World) -> Vec<String> {
    world
        .trace()
        .steps()
        .iter()
        .filter(|step| step.text.starts_with("http "))
        .map(|step| step.text.clone())
        .collect()
}

#[test]
fn the_check_workflow_runs_with_the_store_turned_off_and_never_calls_the_bucket() {
    sim::check(|world| {
        without_store(world);
        let ids = workflow::run_every_job(world);
        assert_eq!(ids.len(), 4, "{ids:?}");
        let comments = FakeComments::default();
        let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
        assert_eq!(
            result.outcome,
            RunOutcome::Succeeded,
            "{:?}",
            result.failures
        );
        assert_eq!(result.ran.len(), 7);
        assert_eq!(result.pull_request, Some(7));
        assert_eq!(comments.kept()[0].pull_request, 7);
        assert!(world.files().read(format!("{ATTEMPT}/jobs.json")).is_some());
        assert!(
            world
                .files()
                .read(format!("{ATTEMPT}/jobs/hub%2Bubuntu-latest.json"))
                .is_some()
        );
        assert_eq!(requests(world), Vec::<String>::new());
        assert_eq!(store::bucket_of(world).keys().count(), 0);
    });
}

#[test]
fn a_planned_job_with_no_summary_in_the_folder_fails_the_check() {
    sim::check(|world| {
        without_store(world);
        world::finished(world.run(async |sys| workflow::jobs(sys).await));
        for id in ["core+ubuntu-latest", "hub+ubuntu-latest", "hub+linux-8cpu"] {
            world::finished(world.run(async |sys| workflow::run(sys, id).await));
        }
        let comments = FakeComments::default();
        let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
        assert_eq!(result.outcome, RunOutcome::Failed);
        assert_eq!(
            result.failures[0],
            CheckFailure::Lost {
                job: "portal+ubuntu-latest".to_owned()
            }
        );
        assert_eq!(requests(world), Vec::<String>::new());
    });
}

#[test]
fn the_store_turned_off_accepts_only_off() {
    let mut world = workflow::machine(1, Branch::PullRequest);
    world.set_variable("UREPO_STORE_REMOTE", "on");
    let error = world
        .run(async |sys| workflow::jobs(sys).await)
        .finished()
        .expect("not killed")
        .expect_err("`on` is refused");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert_eq!(
        error.to_string(),
        "UREPO_STORE_REMOTE is `on`, which is not valid: it is `off`, or unset"
    );
}

/// A workflow cannot unset a variable in some runs only, so it sets it to an
/// empty value, which changes nothing: the trail goes to the store.
#[test]
fn empty_values_change_nothing() {
    let mut world = workflow::machine(2, Branch::PullRequest);
    world.set_variable("UREPO_STORE_REMOTE", "");
    workflow::run_every_job(&mut world);
    let comments = FakeComments::default();
    let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    assert_eq!(result.outcome, RunOutcome::Succeeded);
    let bucket = store::bucket_of(&mut world);
    assert!(bucket.object("pr/7/v1/ci/100/1/jobs.json").is_some());
    assert!(
        bucket
            .object("pr/7/v1/ci/100/1/jobs/hub%2Bubuntu-latest.json")
            .is_some()
    );
    assert!(world.files().paths().all(|path| !path.starts_with(TRAIL)));
}

/// A pull request from a fork writes to no prefix, and with the store turned
/// off a job keeps its trail in the folder and writes nothing else.
#[test]
fn a_fork_with_the_store_turned_off_keeps_its_trail_in_the_folder() {
    let mut world = World::new(3);
    without_store(&mut world);
    store::from_fork(&mut world);
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert_eq!(view.jobs.len(), 4);
    assert!(world.files().read(format!("{ATTEMPT}/jobs.json")).is_some());
    world::finished(world.run(async |sys| workflow::run(sys, "core+ubuntu-latest").await));
    let summary = format!("{ATTEMPT}/jobs/core%2Bubuntu-latest.json");
    assert!(world.files().read(&summary).is_some());
    assert_eq!(requests(&world), Vec::<String>::new());
}

/// With the store on, a pull request from a fork has nowhere to keep its
/// trail: its jobs and its result are refused, and say how to turn it off.
#[test]
fn a_fork_with_the_store_on_is_refused() {
    let mut world = workflow::machine(4, Branch::PullRequest);
    store::from_fork(&mut world);
    let error = world
        .run(async |sys| workflow::run(sys, "core+ubuntu-latest").await)
        .finished()
        .expect("not killed")
        .expect_err("the job is refused");
    assert!(
        error.to_string().contains("UREPO_STORE_REMOTE=off"),
        "{error}"
    );
    let comments = FakeComments::default();
    let error = world
        .run(async |sys| workflow::result(sys, &comments).await)
        .finished()
        .expect("not killed")
        .expect_err("the result is refused");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert!(error.to_string().contains(".urepo/local/trail"), "{error}");
}

#[test]
fn the_status_says_the_variable_turned_the_remote_off() {
    let mut world = World::new(5);
    without_store(&mut world);
    let view = world
        .run(async |sys| {
            WorkspaceStore::open(sys, &store::settings(), "main")
                .expect("the settings are valid")
                .status(store::settings().keep)
                .await
                .expect("the local store lists")
        })
        .finished()
        .expect("not killed");
    let remote = view.remote.expect("[store] names a remote");
    assert!(remote.turned_off);
    assert_eq!(remote.address, "s3://bucket");
    assert_eq!((remote.read.len(), remote.write), (0, None));
    assert_eq!(requests(&world), Vec::<String>::new());
}
