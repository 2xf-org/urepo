//! The walk: what reruns after an edit, and what stays current.

use std::path::Path;
use std::time::Duration;

use urepo_old_core::Error;
use urepo_old_core::run::{RunError, TaskRunRequest, TaskState};
use urepo_sys::Signal;
use urepo_sys::sim::Outcome;

use crate::support::cloud;
use crate::support::world::{self, ROOT};

#[test]
fn a_first_run_runs_every_task() {
    let mut world = cloud::cloud(1);
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert!(
        view.tasks
            .iter()
            .all(|report| report.state == TaskState::Ran),
        "{view:#?}"
    );
    assert_eq!(view.tasks.len(), 7);
    assert_eq!(
        cloud::text(&mut world, "apps/hub/out/hub.txt").as_deref(),
        Some("hub-build\nfn hub\ncore-build\nfn core\n")
    );
}

#[test]
fn a_second_run_is_all_current_and_starts_nothing() {
    let mut world = cloud::cloud(2);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert!(
        view.tasks
            .iter()
            .all(|report| report.state == TaskState::Current),
        "{view:#?}"
    );
    assert_eq!(cloud::spawns(&world, 2), 0);
}

/// Editing one file in Hub runs the tasks of Hub and
/// reports every other task as current, the project nested in Hub's folder
/// included.
#[test]
fn editing_one_file_in_hub_runs_only_the_tasks_of_hub() {
    let mut world = cloud::cloud(3);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(&mut world, &[("apps/hub/main.txt", "fn hub changed\n")]);
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(
        cloud::in_state(&view, TaskState::Ran),
        ["hub:build", "hub:test"]
    );
    assert_eq!(
        cloud::in_state(&view, TaskState::Current).len(),
        5,
        "{view:#?}"
    );
}

#[test]
fn editing_a_file_of_the_nested_project_leaves_hub_current() {
    let mut world = cloud::cloud(4);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(&mut world, &[("apps/hub/api/handler.txt", "fn other\n")]);
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(cloud::in_state(&view, TaskState::Ran), ["hub/api:test"]);
}

/// The early cutoff: Core's build reruns for a changed comment, writes
/// the same output, and the builds that read it stay current.
#[test]
fn a_rerun_with_the_same_outputs_leaves_its_dependents_current() {
    let mut world = cloud::cloud(5);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(
        &mut world,
        &[("packages/core/src.txt", "# edited\nfn core\n")],
    );
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(
        cloud::in_state(&view, TaskState::Ran),
        ["core:build", "core:test"]
    );
    let states = cloud::states(&view);
    for task in ["hub:build", "hub:test", "portal:build", "portal:test"] {
        assert_eq!(states[task], TaskState::Current, "{task}");
    }
}

#[test]
fn a_changed_output_reruns_the_tasks_that_read_it() {
    let mut world = cloud::cloud(6);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(
        &mut world,
        &[("packages/core/src.txt", "# core\nfn core2\n")],
    );
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(cloud::in_state(&view, TaskState::Current), ["hub/api:test"]);
}

#[test]
fn a_hit_restores_deleted_outputs() {
    let mut world = cloud::cloud(7);
    cloud::run(&mut world, "build", &TaskRunRequest::default());
    world
        .files_mut()
        .remove(Path::new(ROOT).join("packages/core/out/core.txt"));
    let view = cloud::run(&mut world, "build", &TaskRunRequest::default());
    assert_eq!(cloud::report(&view, "core:build").state, TaskState::Current);
    assert_eq!(
        cloud::text(&mut world, "packages/core/out/core.txt").as_deref(),
        Some("core-build\nfn core\n")
    );
}

#[test]
fn a_target_selects_its_project_and_what_it_waits_for() {
    let mut world = cloud::cloud(8);
    let recorder = cloud::Recorder::default();
    let view = world
        .run(async |sys| {
            cloud::task_run(
                sys,
                "test",
                Some("hub"),
                &TaskRunRequest::default(),
                &recorder,
            )
            .await
        })
        .finished()
        .unwrap()
        .unwrap();
    let tasks: Vec<String> = view
        .tasks
        .iter()
        .map(|report| report.task.to_string())
        .collect();
    assert_eq!(
        tasks,
        ["core:build", "hub:build", "hub:test", "hub/api:test"]
    );
}

/// The machine state under `.urepo/local` is never an input, at the root or
/// in a project.
#[test]
fn machine_state_is_never_an_input() {
    let mut world = cloud::cloud(9);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(
        &mut world,
        &[
            ("apps/hub/.urepo/local/keys", "state\n"),
            (".urepo/local/other", "state\n"),
        ],
    );
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert!(
        view.tasks
            .iter()
            .all(|report| report.state == TaskState::Current),
        "{view:#?}"
    );
}

/// A signal while a task runs stops its process at once, names it, records
/// nothing of it, and the next run runs it again.
#[test]
fn a_signal_stops_the_running_task_and_names_it() {
    let (mut world, _) = cloud::app(
        10,
        r#"[task.quick]
run = "fake quick"

[task.slow]
run   = "fake slow ms=600000"
after = ["quick"]
"#,
    );
    world.signal_after(Duration::from_secs(1), Signal::Interrupt);
    let recorder = cloud::Recorder::default();
    let outcome = world.run(async |sys| {
        cloud::task_run(sys, "slow", None, &TaskRunRequest::default(), &recorder).await
    });
    let Outcome::Finished(Err(Error::Run(RunError::Stopped { signal, running }))) = outcome else {
        panic!("the run was not stopped: {outcome:?}");
    };
    assert_eq!(signal, Signal::Interrupt);
    let running: Vec<String> = running.iter().map(ToString::to_string).collect();
    assert_eq!(running, ["app:slow"]);
    let last = world.trace().steps().last().expect("steps").time;
    assert!(
        last < Duration::from_secs(2),
        "the run waited until {last:?}"
    );
    assert!(
        cloud::records(world.files())
            .iter()
            .all(|record| record.task.to_string() != "app:slow"),
        "a stopped task was recorded"
    );
    let view = cloud::run(&mut world, "slow", &TaskRunRequest::default());
    assert_eq!(cloud::report(&view, "app:quick").state, TaskState::Current);
    assert_eq!(cloud::report(&view, "app:slow").state, TaskState::Ran);
}

/// The hashes a run keeps never hide an edit: one made in the same instant
/// as the run that kept the file's hash, with the same size and so the same
/// metadata, is read again, since the file had not settled when it was kept.
#[test]
fn an_edit_in_the_instant_after_a_run_is_never_missed() {
    urepo_sys::sim::check(|seed_world| {
        let mut world = cloud::cloud(seed_world.seed());
        cloud::run(&mut world, "test", &TaskRunRequest::default());
        world::write(&mut world, &[("apps/hub/main.txt", "fn hu8\n")]);
        let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
        assert_eq!(
            cloud::in_state(&view, TaskState::Ran),
            ["hub:build", "hub:test"]
        );
    });
}

/// Once a file has settled, a later run reuses its kept hash and does not
/// read it again, and an edit after that still changes its metadata and so
/// runs the tasks that read it.
#[test]
fn a_settled_file_is_not_read_again_until_it_changes() {
    let mut world = cloud::cloud(5);
    let main = format!("{ROOT}/apps/hub/main.txt");
    let reads = |world: &urepo_sys::sim::World, run: u32| {
        world
            .trace()
            .steps()
            .iter()
            .filter(|step| {
                step.run == run
                    && step
                        .text
                        .replace('\\', "/")
                        .starts_with(&format!("read {main} "))
            })
            .count()
    };
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world.advance(Duration::from_secs(5));
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert!(
        reads(&world, 2) > 0,
        "the hash kept in the first run had not settled"
    );
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(reads(&world, 3), 0, "{view:#?}");
    world.advance(Duration::from_secs(5));
    world::write(&mut world, &[("apps/hub/main.txt", "fn hu8\n")]);
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(
        cloud::in_state(&view, TaskState::Ran),
        ["hub:build", "hub:test"]
    );
}
