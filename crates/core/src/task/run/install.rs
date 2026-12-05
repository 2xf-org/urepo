//! The install of the dependencies of each workspace, one time in a run,
//! before the first task that reads the workspace.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

use futures::FutureExt;
use futures::future::Shared;
use urepo_api::path::join;
use urepo_api::{Project, Task, TaskName};
use urepo_sys::BoxFuture;

use crate::hash;
use crate::task::run::process::{self, Ended};
use crate::task::run::runner::Runner;
use crate::task::variables::{self, Asked};

/// Why a task does not run: the install of a workspace that it reads
/// failed.
pub(crate) enum Refused {
    /// This task is the first that the failed install holds. It fails with
    /// the end of the output of the install.
    First(Ended),
    /// An earlier task failed with the install, and this one is skipped for
    /// it.
    After(TaskName),
}

/// An install that each task of its workspace waits for.
type Running<'installs> = Shared<BoxFuture<'installs, Result<(), Ended>>>;

/// The installs of one run, by workspace.
#[derive(Default)]
pub(crate) struct Installs<'installs> {
    runs: Mutex<BTreeMap<String, Running<'installs>>>,
    first: Mutex<BTreeMap<String, TaskName>>,
}

impl<'installs> Installs<'installs> {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Installs the dependencies of the workspace of `project` for `task`,
    /// one time in the run. Each later task waits for that install.
    pub(crate) async fn ensure(
        &self,
        runner: &'installs Runner<'_>,
        project: &'installs Project,
        task: &TaskName,
    ) -> Result<(), Refused> {
        let id = workspace_id(project);
        let install = lock(&self.runs)
            .entry(id.clone())
            .or_insert_with(|| install(runner, project).boxed().shared())
            .clone();
        let Err(ended) = install.await else {
            return Ok(());
        };
        let mut first = lock(&self.first);
        match first.get(&id) {
            Some(failed) => Err(Refused::After(failed.clone())),
            None => {
                first.insert(id, task.clone());
                Err(Refused::First(ended))
            }
        }
    }

    /// Installs the dependencies of the workspace of `project`, when what
    /// they come from changed, with no task.
    pub(crate) async fn ensure_alone(
        &self,
        runner: &'installs Runner<'_>,
        project: &'installs Project,
    ) -> Result<(), Ended> {
        install(runner, project).await
    }
}

/// Installs the dependencies of the workspace of `project`, unless its
/// language installs nothing, or they were installed from the manifests and
/// the lockfile that it has now, with the versions of the pinned tools that
/// it has now, and each folder that the install makes is there. The install
/// runs with the pinned tools of the project first on its `PATH`, and one
/// run of this checkout at a time installs a workspace. A failed install
/// ends with the end of its output, under a line that names it.
async fn install(runner: &Runner<'_>, project: &Project) -> Result<(), Ended> {
    let workspace = &project.workspace;
    let Some(command) = workspace.install.clone() else {
        return Ok(());
    };
    let mut tools = Task::new("install", vec![command.clone()], project.lang.clone());
    tools.tools = project
        .tasks
        .iter()
        .flat_map(|task| task.tools.iter().cloned())
        .collect::<BTreeSet<String>>()
        .into_iter()
        .collect();
    let programs = runner
        .tools()
        .programs(project, &tools)
        .await
        .map_err(|error| Ended::not_started(error.to_string()))?;
    let id = workspace_id(project);
    let _held = runner.locks().take(&format!("install {id}")).await;
    let sys = runner.sys();
    let root = runner.root();
    let file = |path: &str| match sys.read(&root.join(path)) {
        Ok(bytes) => Ok(Some(hash::bytes(&bytes))),
        Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
        Err(error) => Err(Ended::not_started(format!(
            "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
        ))),
    };
    let mut read: BTreeMap<String, Option<String>> = BTreeMap::new();
    for name in &workspace.files {
        let path = join(&workspace.path, name);
        read.insert(path.clone(), file(&path)?);
    }
    for member in runner.projects().values() {
        if member.lang == project.lang && member.workspace.path == workspace.path {
            for name in &workspace.stub {
                let path = join(&member.path, name);
                read.insert(path.clone(), file(&path)?);
            }
        }
    }
    let pinned: Vec<(&str, &str, &str)> = programs
        .pinned
        .iter()
        .map(|pinned| {
            (
                pinned.name.as_str(),
                pinned.version.as_str(),
                pinned.program.as_str(),
            )
        })
        .collect();
    let key = hash::json(&(&command, &read, &pinned));
    let made = workspace.made.iter().all(|folder| {
        sys.metadata(&root.join(join(&workspace.path, folder)))
            .is_ok_and(|found| found.is_some())
    });
    let results = runner.results();
    if made && results.installed(&id).await.as_deref() == Some(key.as_str()) {
        return Ok(());
    }
    let given = variables::given(
        sys,
        runner.config(),
        Asked {
            task: None,
            shard: None,
            programs: &programs,
            ports: &[],
        },
    );
    let folder = root.join(&workspace.path);
    let mut ended = process::run(
        sys,
        std::slice::from_ref(&command),
        &folder,
        &given.values,
        0,
    )
    .await;
    if ended.passed {
        // An install that cannot be noted runs again next time.
        results.set_installed(&id, &key).await;
        return Ok(());
    }
    let place = if workspace.path == "." {
        "at the root".to_owned()
    } else {
        format!("in {}", workspace.path)
    };
    ended.output = format!("{command} failed {place}:\n{}", ended.tail());
    Err(ended)
}

/// What names the workspace of `project` among those of every language.
fn workspace_id(project: &Project) -> String {
    format!("{} {}", project.lang, project.workspace.path)
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
