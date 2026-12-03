//! What other folders call: the release's task runner, the keys of a
//! project computed without running, and an extension's `inputs` answer.

use std::collections::BTreeMap;
use std::path::Path;

use urepo_core::model::{ProjectName, TaskAddress};
use urepo_core::release::{ReleaseTasks, TaskRunner, TasksOutcome};
use urepo_core::run::{Confirmation, TaskKey, TaskRunRequest, TaskState, Unobserved};
use urepo_core::{Error, ExitStatus, Fault, run};
use urepo_sys::sim::World;

use crate::support::cloud;
use crate::support::extension::FakeExtension;
use crate::support::loaded::Loaded;
use crate::support::process;
use crate::support::session;
use crate::support::world::{self, ROOT};

fn release_tasks(world: &mut World, tasks: &[&str]) -> TasksOutcome {
    try_release_tasks(world, tasks).expect("the fixture is valid")
}

fn try_release_tasks(world: &mut World, tasks: &[&str]) -> Result<TasksOutcome, Error> {
    let addresses: Vec<TaskAddress> = tasks
        .iter()
        .map(|task| task.parse().expect("the fixture is valid"))
        .collect();
    world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new())
                .await
                .expect("the fixture is valid");
            let store = loaded.store(sys).expect("the fixture is valid");
            let runner = ReleaseTasks {
                scheduler: loaded.scheduler(&store),
                catalog: session::no_extensions(),
                outside: session::outside(),
                observer: &Unobserved,
                confirmation: Confirmation::Ask,
            };
            runner.run(sys, Path::new(ROOT), &addresses).await
        })
        .finished()
        .expect("the run is not killed")
}

/// A run that cannot happen is the scheduler's error, which the reconciler
/// wraps with the release and its exit status, not a failed task.
#[test]
fn the_release_runner_returns_an_error_when_its_tasks_cannot_run() {
    let (mut world, _) = cloud::app(4, "[task.pack]\nrun = \"fake pack\"\noutputs = [\"[\"]\n");
    let error = try_release_tasks(&mut world, &["app:pack"]).expect_err("an output is no glob");
    assert_eq!(error.exit_status(), ExitStatus::Invalid, "{error}");
}

#[test]
fn the_release_runner_says_whether_its_tasks_succeeded() {
    let (mut world, _) = cloud::app(
        1,
        "[task.good]\nrun = \"fake good\"\n\n[task.bad]\nrun = \"fake bad fail\"\n",
    );
    assert_eq!(
        release_tasks(&mut world, &["app:good"]),
        TasksOutcome::Succeeded
    );
    assert_eq!(release_tasks(&mut world, &[]), TasksOutcome::Succeeded);
    let TasksOutcome::Failed { output } = release_tasks(&mut world, &["app:good", "app:bad"])
    else {
        panic!("a failing task fails the release's tasks");
    };
    assert_eq!(output, "app:bad:\nran bad");
}

/// `prepare` runs in the workspace at the root it is given, with that
/// workspace's own tasks: a checkout of another commit defines `build` its
/// own way, and its root, not the workspace's, decides which runs.
#[test]
fn the_release_runner_prepares_in_the_root_it_is_given() {
    let (mut world, started) = cloud::app(3, "[task.build]\nrun = \"fake old fail\"\n");
    let tree = Path::new(ROOT).join(".urepo/local/trees/commit");
    for (path, text) in [
        (".urepo/urepo.toml", cloud::ROOT_FILE),
        (".gitignore", "out/\n"),
        (
            "app/urepo.toml",
            "[project]\nname = \"app\"\n\n[task.build]\nrun = \"fake new\"\n",
        ),
    ] {
        world.files_mut().write(tree.join(path), text);
    }
    let build: Vec<TaskAddress> = vec!["app:build".parse().unwrap()];
    let (here, there) = world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new())
                .await
                .expect("the fixture is valid");
            let store = loaded.store(sys).expect("the fixture is valid");
            let runner = ReleaseTasks {
                scheduler: loaded.scheduler(&store),
                catalog: session::no_extensions(),
                outside: session::outside(),
                observer: &Unobserved,
                confirmation: Confirmation::Ask,
            };
            let here = runner.run(sys, Path::new(ROOT), &build).await;
            let there = runner.run(sys, &tree, &build).await;
            (
                here.expect("the workspace runs"),
                there.expect("the checkout runs"),
            )
        })
        .finished()
        .expect("the run is not killed");
    assert!(matches!(here, TasksOutcome::Failed { .. }), "{here:?}");
    assert_eq!(there, TasksOutcome::Succeeded);
    let scripts: Vec<String> = started
        .lock()
        .unwrap()
        .iter()
        .map(|started| started.script.clone())
        .collect();
    assert_eq!(scripts, ["fake old fail", "fake new"]);
}

#[test]
fn the_keys_of_a_project_are_known_without_running() {
    let mut world = cloud::cloud(2);
    cloud::run(&mut world, "build", &TaskRunRequest::default());
    world::write(&mut world, &[("apps/hub/main.txt", "changed\n")]);
    let project: ProjectName = "hub".parse().unwrap();
    let keys: BTreeMap<TaskAddress, TaskKey> = world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new()).await?;
            let store = loaded.store(sys)?;
            run::project_keys(
                sys,
                &loaded.graph,
                &loaded.registry,
                &loaded.tools,
                store.local().records(),
                &project,
            )
            .await
        })
        .finished()
        .unwrap()
        .unwrap();
    let states: Vec<(String, &str)> = keys
        .iter()
        .map(|(task, key)| {
            let state = match key {
                TaskKey::Recorded { .. } => "recorded",
                TaskKey::Unrecorded { .. } => "unrecorded",
                TaskKey::Waiting { .. } => "waiting",
                TaskKey::NotApplicable { .. } => "not applicable",
            };
            (task.to_string(), state)
        })
        .collect();
    assert_eq!(
        states,
        [
            ("hub:build".to_owned(), "unrecorded"),
            ("hub:test".to_owned(), "waiting")
        ]
    );
    assert_eq!(cloud::spawns(&world, 2), 0);
}

fn run_locking(world: &mut World) -> TaskState {
    let view = world
        .run(async |sys| {
            // It finds one project, `ext`, supplies its task `lint`, and adds
            // the workspace file `ext.lock` and a value to its key.
            let locking = FakeExtension::new("locking")
                .discovers(&["ext"])
                .supplies("lint", "fake lint")
                .adds_inputs("ext", &["ext.lock"], &[("mode", "strict")])
                .boxed();
            cloud::task_run_with(
                sys,
                "lint",
                None,
                &TaskRunRequest::default(),
                &Unobserved,
                vec![locking],
            )
            .await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the fixture is valid");
    view.tasks[0].state
}

#[test]
fn a_file_an_extension_adds_to_the_inputs_stales_its_task() {
    let mut world = World::new(3);
    world::write(
        &mut world,
        &[
            (
                ".urepo/urepo.toml",
                "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nextensions = [\"locking\"]\n",
            ),
            ("ext/source.txt", "source\n"),
            ("ext.lock", "one\n"),
        ],
    );
    process::serve(&mut world);
    assert_eq!(run_locking(&mut world), TaskState::Ran);
    assert_eq!(run_locking(&mut world), TaskState::Current);
    world
        .files_mut()
        .write(Path::new(ROOT).join("ext.lock"), "two\n");
    assert_eq!(run_locking(&mut world), TaskState::Ran);
}
