//! The walk of §4.4: what reruns after an edit, and what stays current.

use std::path::Path;

use urepo_core::run::{TaskRunRequest, TaskState};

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

/// W5's acceptance: editing one file in Hub runs the tasks of Hub and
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

/// §4.4's early cutoff: Core's build reruns for a changed comment, writes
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

/// The machine state under `.urepo/local`, such as an image's digest, is
/// never an input, at the root or in a project.
#[test]
fn machine_state_is_never_an_input() {
    let mut world = cloud::cloud(9);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(
        &mut world,
        &[
            ("apps/hub/.urepo/local/image-hub.digest", "sha256:1\n"),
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
