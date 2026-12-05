//! The views that run nothing: a dry run, `urepo task why` and the state
//! column of `urepo task list`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use urepo_old_core::model::{DryRun, TaskAddress};
use urepo_old_core::run::{
    InputChange, InputChangeKind, Reason, TaskListView, TaskRunRequest, TaskState, TaskWhyView,
};
use urepo_sys::sim::World;

use crate::support::cloud;
use crate::support::loaded::Loaded;
use crate::support::world::{self, ROOT};

fn why(world: &mut World, task: &str) -> TaskWhyView {
    world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new()).await?;
            let store = loaded.store(sys)?;
            loaded.scheduler(&store).task_why(sys, task).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the fixture is valid")
}

fn list(world: &mut World, target: Option<&str>) -> TaskListView {
    world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new()).await?;
            let store = loaded.store(sys)?;
            loaded
                .scheduler(&store)
                .task_list(sys, target, Path::new(ROOT))
                .await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the fixture is valid")
}

fn snapshot(world: &mut World) -> BTreeMap<PathBuf, Vec<u8>> {
    let files = world.files();
    files
        .paths()
        .filter_map(|path| Some((path.to_path_buf(), files.read(path)?.to_vec())))
        .collect()
}

fn address(text: &str) -> TaskAddress {
    text.parse().expect("the fixture is valid")
}

#[test]
fn a_dry_run_reports_what_would_run_and_why_and_changes_nothing() {
    let mut world = cloud::cloud(1);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(&mut world, &[("apps/hub/main.txt", "fn hub changed\n")]);
    let before = snapshot(&mut world);
    let dry = TaskRunRequest {
        dry_run: DryRun::On,
        ..TaskRunRequest::default()
    };
    let view = cloud::run(&mut world, "test", &dry);
    assert_eq!(cloud::spawns(&world, 2), 0);
    assert_eq!(snapshot(&mut world), before);
    let build = cloud::report(&view, "hub:build");
    assert_eq!(
        (build.state, &build.reason),
        (TaskState::Stale, &Reason::Unrecorded)
    );
    assert!(build.key.is_some());
    let test = cloud::report(&view, "hub:test");
    assert_eq!(test.state, TaskState::Waiting);
    assert_eq!(
        test.reason,
        Reason::Waiting {
            on: vec![address("hub:build")]
        }
    );
    assert_eq!(cloud::in_state(&view, TaskState::Current).len(), 5);
}

#[test]
fn a_task_without_outputs_gives_its_key_to_a_dry_run() {
    let (mut world, _) = cloud::app(
        2,
        r#"
[task.lint]
run = "fake lint"

[task.report]
run   = "fake report"
after = ["lint"]
"#,
    );
    let dry = TaskRunRequest {
        dry_run: DryRun::On,
        ..TaskRunRequest::default()
    };
    let view = cloud::run(&mut world, "report", &dry);
    assert_eq!(
        cloud::states(&view)["app:report"],
        TaskState::Stale,
        "the key of `lint` is known before it runs"
    );
}

#[test]
fn why_names_the_record_of_a_current_task() {
    let mut world = cloud::cloud(3);
    let run = cloud::run(&mut world, "test", &TaskRunRequest::default());
    let view = why(&mut world, "hub:build");
    assert_eq!(view.state, TaskState::Current);
    let record = view.record.expect("the record that satisfied it");
    assert_eq!(Some(record.key), cloud::report(&run, "hub:build").key);
    assert_eq!(view.previous, view.key);
    assert!(view.changes.is_empty());
}

#[test]
fn why_lists_the_changed_input_files_of_a_stale_task() {
    let mut world = cloud::cloud(4);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(
        &mut world,
        &[
            ("apps/hub/main.txt", "fn hub changed\n"),
            ("apps/hub/new.txt", "new\n"),
        ],
    );
    let view = why(&mut world, "hub:build");
    assert_eq!(view.state, TaskState::Stale);
    assert_eq!(view.reason, Reason::Unrecorded);
    assert_ne!(view.previous, view.key);
    let fields: Vec<&str> = view
        .changes
        .iter()
        .map(|change| change.field.as_str())
        .collect();
    assert_eq!(fields, ["inputs"]);
    assert_eq!(
        view.files,
        [
            InputChange {
                path: "apps/hub/main.txt".to_owned(),
                change: InputChangeKind::Modified,
            },
            InputChange {
                path: "apps/hub/new.txt".to_owned(),
                change: InputChangeKind::Added,
            },
        ]
    );
}

#[test]
fn why_names_a_changed_variable_and_the_last_failure() {
    let (mut world, _) = cloud::app(5, "[task.check]\nrun = \"fake check fail\"\n");
    cloud::run(&mut world, "check", &TaskRunRequest::default());
    let failed = why(&mut world, "app:check");
    assert_eq!(failed.failure.map(|failure| failure.status), Some(Some(1)));
    world::write(
        &mut world,
        &[(
            "app/urepo.toml",
            "[project]\nname = \"app\"\n\n[env]\nOWN = \"changed\"\n\n[task.check]\nrun = \"fake check fail\"\n",
        )],
    );
    let changed = why(&mut world, "app:check");
    assert!(changed.failure.is_none(), "the new key never failed");
    let change = &changed.changes[0];
    assert_eq!(change.field, "env.OWN");
    assert_eq!(change.before, Some("project".into()));
    assert_eq!(change.after, Some("changed".into()));
}

/// Decision 13: every surface agrees that a task whose current key failed
/// here is failed, until its inputs change.
#[test]
fn task_list_reports_a_key_that_failed_here_as_failed() {
    let (mut world, _) = cloud::app(5, "[task.check]\nrun = \"fake check fail\"\n");
    let before = list(&mut world, Some("app"));
    assert_eq!(before.tasks[0].state, TaskState::Stale);
    cloud::run(&mut world, "check", &TaskRunRequest::default());
    let failed = list(&mut world, Some("app"));
    assert_eq!(
        (failed.tasks[0].state, &failed.tasks[0].reason),
        (TaskState::Failed, &Reason::Exited { status: Some(1) })
    );
    let json = serde_json::to_value(&failed).unwrap();
    assert_eq!(json["tasks"][0]["state"], "failed");
    assert_eq!(json["tasks"][0]["reason"]["why"], "exited");
    world::write(
        &mut world,
        &[(
            "app/urepo.toml",
            "[project]\nname = \"app\"\n\n[env]\nOWN = \"changed\"\n\n[task.check]\nrun = \"fake check fail\"\n",
        )],
    );
    let changed = list(&mut world, Some("app"));
    assert_eq!(
        changed.tasks[0].state,
        TaskState::Stale,
        "the new key never failed"
    );
}

#[test]
fn why_says_which_tasks_a_waiting_task_waits_for() {
    let mut world = cloud::cloud(6);
    let view = why(&mut world, "hub:test");
    assert_eq!(view.state, TaskState::Waiting);
    assert_eq!(
        view.reason,
        Reason::Waiting {
            on: vec![address("hub:build")]
        }
    );
    assert_eq!(view.previous, None);
}

#[test]
fn task_list_says_whether_each_task_is_current() {
    let mut world = cloud::cloud(7);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(&mut world, &[("apps/hub/main.txt", "fn hub changed\n")]);
    let view = list(&mut world, Some("hub"));
    let states: Vec<(String, TaskState)> = view
        .tasks
        .iter()
        .map(|entry| (entry.entry.task.to_string(), entry.state))
        .collect();
    assert_eq!(
        states,
        [
            ("hub:build".to_owned(), TaskState::Stale),
            ("hub:test".to_owned(), TaskState::Waiting),
            ("hub/api:test".to_owned(), TaskState::Current),
        ]
    );
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(json["tasks"][0]["task"], "hub:build");
    assert_eq!(json["tasks"][0]["state"], "stale");
}
