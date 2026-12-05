//! The check workflow: `urepo ci jobs` and `urepo ci run` on machines that
//! share one bucket.

use urepo_old_core::run::{RunOutcome, TaskState};

use urepo_old_core::{ExitStatus, Exits, Fault};
use urepo_sys::sim::World;

use crate::support::store::{self, Job};
use crate::support::workflow::{self, OUTPUT, SUMMARY};
use crate::support::world;

/// A pull request machine whose bucket holds what the main branch recorded
/// for the `cloud` workspace as it is, with `changes` made to its files.
fn pull_request_after_main(seed: u64, changes: &[(&str, &str)]) -> World {
    let mut main = workflow::machine(seed, Job::Main);
    workflow::run_every_job(&mut main);
    let mut pull_request = workflow::machine(seed + 1000, Job::PullRequest);
    store::carry(&mut main, &mut pull_request);
    world::write(&mut pull_request, changes);
    pull_request
}

fn text(world: &mut World, path: &str) -> String {
    String::from_utf8(world.files().read(path).expect("written").to_vec()).expect("text")
}

#[test]
fn a_pull_request_that_changes_one_project_starts_a_job_for_its_tasks_only() {
    let mut world = pull_request_after_main(1, &[("apps/portal/page.txt", "page two\n")]);
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert_eq!(view.jobs.len(), 1);
    assert_eq!(view.jobs[0].runner, "ubuntu-latest");
    assert_eq!(
        view.jobs[0]
            .stale
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["portal:build", "portal:test"]
    );
}

#[test]
fn nothing_stale_is_an_empty_matrix() {
    let mut world = pull_request_after_main(2, &[]);
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert!(view.jobs.is_empty());
    assert_eq!(text(&mut world, OUTPUT), "jobs=[]\n");
}

/// Each product, the first segment of its projects' names, runs in a job of
/// its own on each runner label it uses.
#[test]
fn the_matrix_is_one_entry_per_runner_label_and_group() {
    let mut world = workflow::machine(3, Job::PullRequest);
    world.files_mut().write(OUTPUT, "earlier=1\n");
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    let jobs: Vec<(&str, &str)> = view
        .jobs
        .iter()
        .map(|job| (job.runner.as_str(), job.group.as_str()))
        .collect();
    assert_eq!(
        jobs,
        [
            ("linux-8cpu", "hub"),
            ("ubuntu-latest", "core"),
            ("ubuntu-latest", "hub"),
            ("ubuntu-latest", "portal"),
        ]
    );
    assert_eq!(view.jobs[0].stale, ["hub/api:test".parse().unwrap()]);
    assert_eq!(
        text(&mut world, OUTPUT),
        "earlier=1\njobs=[{\"group\":\"hub\",\"runner\":\"linux-8cpu\"},{\"group\":\"core\",\"runner\":\"ubuntu-latest\"},{\"group\":\"hub\",\"runner\":\"ubuntu-latest\"},{\"group\":\"portal\",\"runner\":\"ubuntu-latest\"}]\n"
    );
}

/// A task with `job` runs in a group of its own, `<project group>/<job>`,
/// which `urepo ci run` takes like any other group.
#[test]
fn a_task_with_a_job_runs_in_a_group_of_its_own() {
    let mut world = workflow::machine(6, Job::PullRequest);
    world::write(
        &mut world,
        &[(
            "apps/portal/urepo.toml",
            "[project]\nname    = \"portal\"\ndepends = [\"core\"]\n\n\
             [task.build]\nrun     = \"fake portal-build in=page.txt in=../../packages/core/out/core.txt out=out/portal.txt\"\n\
             after   = [\"^build\"]\ninputs  = [\".\"]\noutputs = [\"out/portal.txt\"]\n\n\
             [task.test]\nrun    = \"fake portal-test in=out/portal.txt\"\nafter  = [\"build\"]\n\
             inputs = [\".\"]\njob    = \"e2e\"\n",
        )],
    );
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    let jobs: Vec<(&str, &str)> = view
        .jobs
        .iter()
        .map(|job| (job.runner.as_str(), job.group.as_str()))
        .collect();
    assert_eq!(
        jobs,
        [
            ("linux-8cpu", "hub"),
            ("ubuntu-latest", "core"),
            ("ubuntu-latest", "hub"),
            ("ubuntu-latest", "portal"),
            ("ubuntu-latest", "portal/e2e"),
        ]
    );
    let run = world::finished(
        world.run(async |sys| workflow::run(sys, "ubuntu-latest", "portal/e2e").await),
    );
    let ran: Vec<String> = run
        .run
        .tasks
        .iter()
        .map(|report| report.task.to_string())
        .collect();
    assert_eq!(ran, ["core:build", "portal:build", "portal:test"]);
}

/// A job resolves again: what the main branch recorded is current, so a
/// pull request's job with nothing changed runs nothing and says so.
#[test]
fn a_job_runs_only_what_is_still_stale() {
    let mut world = pull_request_after_main(4, &[("apps/hub/main.txt", "fn hub two\n")]);
    let view =
        world::finished(world.run(async |sys| workflow::run(sys, "ubuntu-latest", "hub").await));
    let states: Vec<(String, TaskState)> = view
        .run
        .tasks
        .iter()
        .map(|report| (report.task.to_string(), report.state))
        .collect();
    assert_eq!(
        states,
        [
            ("core:build".to_owned(), TaskState::Current),
            ("hub:build".to_owned(), TaskState::Ran),
            ("hub:test".to_owned(), TaskState::Ran),
        ]
    );
    let summary = text(&mut world, SUMMARY);
    assert!(
        summary.starts_with("### hub on ubuntu-latest\n\n| task | state | time |\n"),
        "{summary}"
    );
    assert!(
        summary.contains("| `core:build` | current |  |\n"),
        "{summary}"
    );
    let mut idle = pull_request_after_main(5, &[]);
    let view = world::finished(idle.run(async |sys| workflow::run(sys, "linux-8cpu", "hub").await));
    assert!(view.run.tasks.is_empty());
    assert_eq!(
        text(&mut idle, SUMMARY),
        "### hub on linux-8cpu\n\nEvery task is current.\n"
    );
}

/// Only a push to main writes the bucket; a pull request reads it.
#[test]
fn a_pull_request_writes_nothing_to_the_bucket() {
    let mut world = workflow::machine(6, Job::PullRequest);
    workflow::run_every_job(&mut world);
    assert_eq!(store::bucket_of(&mut world).keys().count(), 0);
    let mut main = workflow::machine(7, Job::Main);
    workflow::run_every_job(&mut main);
    let keys: Vec<String> = store::bucket_of(&mut main)
        .keys()
        .map(str::to_owned)
        .collect();
    assert!(!keys.is_empty());
    assert!(
        keys.iter().all(|key| key.starts_with("trusted/v1/")),
        "{keys:?}"
    );
}

#[test]
fn a_failed_task_exits_one_and_the_summary_marks_it() {
    let mut world = workflow::machine(8, Job::PullRequest);
    world::write(&mut world, &[("apps/hub/fail.txt", "yes\n")]);
    let view =
        world::finished(world.run(async |sys| workflow::run(sys, "ubuntu-latest", "hub").await));
    assert_eq!(view.run.outcome, RunOutcome::Failed);
    assert_eq!(view.exit_status(), ExitStatus::TaskFailed);
    let summary = text(&mut world, SUMMARY);
    assert!(summary.contains("| `hub:test` | **failed** |"), "{summary}");
}

#[test]
fn a_runner_no_task_runs_on_is_refused() {
    let mut world = workflow::machine(9, Job::PullRequest);
    let error = world
        .run(async |sys| workflow::run(sys, "macos-latest", "hub").await)
        .finished()
        .expect("not killed")
        .expect_err("no task runs on macos-latest");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert_eq!(
        error.to_string(),
        "no task of the group `hub` runs on `macos-latest`"
    );
}
