//! The `cloud` workspace the scheduler's tests run, a one-project
//! workspace, a recording observer, and what a run's view and the store
//! hold afterwards. Its tasks run the `fake` script of [`super::process`].

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use urepo_old_core::Error;
use urepo_old_core::extension::Extension;
use urepo_old_core::key::Key;
use urepo_old_core::model::TaskAddress;
use urepo_old_core::run::{RunObserver, TaskReport, TaskRunRequest, TaskRunView, TaskState};
use urepo_old_core::store::Record;
use urepo_sys::sim::{Files, Outcome, World};
use urepo_sys::{Stream, Sys};

use super::loaded::Loaded;
use super::process::{self, Started};
use super::store;
use super::world::{self, ROOT};

/// The root file: no tools, no extensions.
pub(crate) const ROOT_FILE: &str = r#"[workspace]
name    = "cloud"
urepo = "0.1.0"

[env]
SHARED = "workspace"
"#;

/// The `cloud` fixture, modelled on a typical product: Core,
/// Hub with its API nested in its folder as a project of its own, and
/// Portal, both of which build on Core's output.
///
/// ```text
/// core      packages/core      build (strip) -> test
/// hub       apps/hub           build (after ^build) -> test
/// hub/api   apps/hub/api       test
/// portal    apps/portal        build (after ^build) -> test
/// ```
pub(crate) const CLOUD: [(&str, &str); 10] = [
    (".urepo/urepo.toml", ROOT_FILE),
    (".gitignore", "out/\n"),
    (
        "packages/core/urepo.toml",
        r#"[project]
name = "core"

[task.build]
run     = "fake core-build in=src.txt out=out/core.txt strip"
outputs = ["out/core.txt"]

[task.test]
run   = "fake core-test in=out/core.txt in=src.txt"
after = ["build"]
"#,
    ),
    ("packages/core/src.txt", "# core\nfn core\n"),
    (
        "apps/hub/urepo.toml",
        r#"[project]
name    = "hub"
depends = ["core"]

[task.build]
run     = "fake hub-build in=main.txt in=../../packages/core/out/core.txt out=out/hub.txt"
after   = ["^build"]
inputs  = ["."]
outputs = ["out/hub.txt"]

[task.test]
run    = "fake hub-test in=out/hub.txt"
after  = ["build"]
inputs = ["."]
"#,
    ),
    ("apps/hub/main.txt", "fn hub\n"),
    (
        "apps/hub/api/urepo.toml",
        r#"[project]
name = "hub/api"

[task.test]
run = "fake api-test in=handler.txt"
"#,
    ),
    ("apps/hub/api/handler.txt", "fn handler\n"),
    (
        "apps/portal/urepo.toml",
        r#"[project]
name    = "portal"
depends = ["core"]

[task.build]
run     = "fake portal-build in=page.txt in=../../packages/core/out/core.txt out=out/portal.txt"
after   = ["^build"]
inputs  = ["."]
outputs = ["out/portal.txt"]

[task.test]
run    = "fake portal-test in=out/portal.txt"
after  = ["build"]
inputs = ["."]
"#,
    ),
    ("apps/portal/page.txt", "page\n"),
];

/// A world of `seed` with the `cloud` fixture and its processes.
pub(crate) fn cloud(seed: u64) -> World {
    let mut world = World::new(seed);
    world::write(&mut world, &CLOUD);
    process::serve(&mut world);
    world
}

/// An observer that keeps what it saw.
#[derive(Default)]
pub(crate) struct Recorder {
    pub(crate) output: Mutex<Vec<u8>>,
    pub(crate) settled: Mutex<Vec<TaskReport>>,
    pub(crate) confirmed: Mutex<Vec<String>>,
}

impl RunObserver for Recorder {
    fn confirm(&self, _: &TaskAddress, text: &str) {
        self.confirmed
            .lock()
            .expect("no call panics while holding the lock")
            .push(text.to_owned());
    }

    fn output(&self, _: &TaskAddress, _: Stream, bytes: &[u8]) {
        self.output
            .lock()
            .expect("no call panics while holding the lock")
            .extend_from_slice(bytes);
    }

    fn settled(&self, report: &TaskReport) {
        self.settled
            .lock()
            .expect("no call panics while holding the lock")
            .push(report.clone());
    }
}

/// Runs `urepo task run <task> [target]` from the root, with no extensions.
pub(crate) async fn task_run(
    sys: &dyn Sys,
    task: &str,
    target: Option<&str>,
    options: &TaskRunRequest,
    observer: &dyn RunObserver,
) -> Result<TaskRunView, Error> {
    task_run_with(sys, task, target, options, observer, Vec::new()).await
}

/// Runs `urepo task run <task> [target]` from the root, with `available` as
/// the extensions the root file may enable.
pub(crate) async fn task_run_with(
    sys: &dyn Sys,
    task: &str,
    target: Option<&str>,
    options: &TaskRunRequest,
    observer: &dyn RunObserver,
    available: Vec<Box<dyn Extension>>,
) -> Result<TaskRunView, Error> {
    let loaded = Loaded::new(sys, available).await?;
    let store = loaded.store(sys)?;
    loaded
        .scheduler(&store)
        .task_run(sys, task, target, Path::new(ROOT), options, observer)
        .await
}

/// Runs `urepo task run <task>` over the whole workspace in `world`, and
/// returns its view.
pub(crate) fn run(world: &mut World, task: &str, options: &TaskRunRequest) -> TaskRunView {
    observed(world, task, options, &Recorder::default())
}

/// As [`run`], with `observer`.
pub(crate) fn observed(
    world: &mut World,
    task: &str,
    options: &TaskRunRequest,
    observer: &dyn RunObserver,
) -> TaskRunView {
    let outcome = world.run(async |sys| task_run(sys, task, None, options, observer).await);
    match outcome {
        Outcome::Finished(Ok(view)) => view,
        Outcome::Finished(Err(error)) => panic!("the run failed: {error}"),
        Outcome::Killed => panic!("the run was killed"),
    }
}

/// A world of `seed` with one project, `app` in the folder `app`, whose
/// file holds `tasks` after its `[project]` and `[env]` tables, and the
/// processes it started.
pub(crate) fn app(seed: u64, tasks: &str) -> (World, Arc<Mutex<Vec<Started>>>) {
    let mut world = World::new(seed);
    let file = format!("[project]\nname = \"app\"\n\n[env]\nOWN = \"project\"\n\n{tasks}");
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", ROOT_FILE),
            (".gitignore", "out/\n"),
            ("app/urepo.toml", &file),
            ("app/data.txt", "data\n"),
        ],
    );
    let started = Arc::default();
    process::serve_into(&mut world, Arc::clone(&started));
    (world, started)
}

/// The state of each task of `view`, by address.
pub(crate) fn states(view: &TaskRunView) -> BTreeMap<String, TaskState> {
    view.tasks
        .iter()
        .map(|report| (report.task.to_string(), report.state))
        .collect()
}

/// The tasks of `view` in `state`, by address.
pub(crate) fn in_state(view: &TaskRunView, state: TaskState) -> Vec<String> {
    view.tasks
        .iter()
        .filter(|report| report.state == state)
        .map(|report| report.task.to_string())
        .collect()
}

/// The report of `task` in `view`.
pub(crate) fn report<'view>(view: &'view TaskRunView, task: &str) -> &'view TaskReport {
    view.tasks
        .iter()
        .find(|report| report.task.to_string() == task)
        .unwrap_or_else(|| panic!("{task} is not in the run"))
}

/// How many `sh -c` processes the world started in its runs from `from`
/// on, counting from one.
pub(crate) fn spawns(world: &World, run: u32) -> usize {
    world
        .trace()
        .steps()
        .iter()
        .filter(|step| step.run == run && step.text.starts_with("spawn sh "))
        .count()
}

/// The record of `key` in `files`, when there is one.
pub(crate) fn record(files: &Files, key: &Key) -> Option<Record> {
    files.read(store::record_path(key)).and_then(Record::parse)
}

/// Every record in `files` that parses.
pub(crate) fn records(files: &Files) -> Vec<Record> {
    store::records(files)
        .into_iter()
        .filter_map(|(_, record)| record)
        .collect()
}

/// The text of the file at `path`, relative to the root.
pub(crate) fn text(world: &mut World, path: &str) -> Option<String> {
    world
        .files()
        .read(Path::new(ROOT).join(path))
        .map(|bytes| String::from_utf8_lossy(bytes).into_owned())
}
