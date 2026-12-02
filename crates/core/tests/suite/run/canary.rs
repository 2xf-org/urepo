//! The canary (W12, §4.7): every task runs while ignoring the store, and a
//! result that disagrees with its record is reported, its record removed,
//! and the canary fails.

use urepo_core::run::{
    CanaryVerdict, CiCanaryView, Confirmation, RunOutcome, TaskRunRequest, TaskState,
};
use urepo_sys::sim::World;

use crate::support::cloud::{self, Recorder};
use crate::support::loaded::Loaded;
use crate::support::world;

fn canary(world: &mut World) -> CiCanaryView {
    let recorder = Recorder::default();
    world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new()).await?;
            let store = loaded.store(sys)?;
            loaded
                .scheduler(&store)
                .ci_canary(sys, Confirmation::Ask, &recorder)
                .await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the fixture is valid")
}

/// A task that reads `../shared.txt` without declaring it, and one that
/// fails whenever `../flaky` exists, which it does not declare either.
const UNDECLARED: &str = r#"
[task.build]
run     = "fake build in=data.txt in=../shared.txt out=out/build.txt"
inputs  = ["data.txt"]
outputs = ["out/build.txt"]

[task.flaky]
run    = "fake flaky failif=../flaky"
inputs = ["data.txt"]
"#;

/// W12's acceptance: a task with a deliberately undeclared input is
/// reported and its record removed.
#[test]
fn a_task_with_an_undeclared_input_is_reported_and_its_record_removed() {
    let (mut world, _) = cloud::app(1, UNDECLARED);
    world::write(&mut world, &[("shared.txt", "one\n")]);
    let first = cloud::run(&mut world, "build", &TaskRunRequest::default());
    let key = first.tasks[0].key.unwrap();
    assert!(cloud::record(world.files(), &key).is_some());
    world::write(&mut world, &[("shared.txt", "two\n")]);
    let view = canary(&mut world);
    let build = view
        .tasks
        .iter()
        .find(|report| report.task.to_string() == "app:build")
        .unwrap();
    assert_eq!(build.verdict, CanaryVerdict::OutputsDiffer);
    assert_eq!(
        build.key,
        Some(key),
        "the undeclared input left the key as it was"
    );
    assert_ne!(build.recorded, build.produced);
    assert!(build.removed);
    assert!(cloud::record(world.files(), &key).is_none());
    assert_eq!(view.outcome, RunOutcome::Failed);
    let after = cloud::run(&mut world, "build", &TaskRunRequest::default());
    assert_eq!(after.tasks[0].state, TaskState::Ran);
}

#[test]
fn a_recorded_task_that_now_fails_is_reported_and_its_record_removed() {
    let (mut world, _) = cloud::app(2, UNDECLARED);
    world::write(&mut world, &[("shared.txt", "one\n")]);
    let first = cloud::run(&mut world, "flaky", &TaskRunRequest::default());
    let key = first.tasks[0].key.unwrap();
    world::write(&mut world, &[("flaky", "")]);
    let view = canary(&mut world);
    let flaky = view
        .tasks
        .iter()
        .find(|report| report.task.to_string() == "app:flaky")
        .unwrap();
    assert_eq!(flaky.verdict, CanaryVerdict::NowFails);
    assert_eq!(flaky.state, TaskState::Failed);
    assert!(cloud::record(world.files(), &key).is_none());
    assert_eq!(view.outcome, RunOutcome::Failed);
}

#[test]
fn a_clean_workspace_passes_the_canary_and_keeps_its_records() {
    let mut world = cloud::cloud(3);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    let records = cloud::records(world.files()).len();
    let view = canary(&mut world);
    assert!(
        view.tasks
            .iter()
            .all(|report| report.verdict == CanaryVerdict::Agreed && !report.removed),
        "{view:#?}"
    );
    assert_eq!(view.outcome, RunOutcome::Succeeded);
    assert_eq!(cloud::records(world.files()).len(), records);
    assert_eq!(cloud::spawns(&world, 2), 7, "the canary runs every task");
}

#[test]
fn the_canary_records_a_task_that_had_no_record() {
    let mut world = cloud::cloud(4);
    let view = canary(&mut world);
    assert!(
        view.tasks
            .iter()
            .all(|report| report.verdict == CanaryVerdict::Unrecorded)
    );
    assert_eq!(view.outcome, RunOutcome::Succeeded);
    let again = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert!(
        again
            .tasks
            .iter()
            .all(|report| report.state == TaskState::Current)
    );
}
