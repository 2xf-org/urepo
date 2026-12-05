//! The results of tasks on this machine, in `~/.urepo/cache`.
//!
//! - `tasks/<key>/result.json` says that the task with that key passed, and
//!   `tasks/<key>/files/` holds its outputs at their paths from the folder of
//!   the project. The folder appears whole or not at all.
//! - `last/<repository>/<project>/<task>.json` holds the inputs of the last
//!   run of a task that passed, so that the next run can say why it runs.
//! - `machine/` holds what never leaves this machine, and what CI does not
//!   keep between runs: `machine/tasks/<key>/` for a task with `secrets`,
//!   and `machine/installs/<repository>/<workspace>` with what the
//!   dependencies of a workspace were installed from.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use urepo_api::path::{inside, stays_below};
use urepo_api::{Results, TaskName};
use urepo_sys::{BoxFuture, Sys, place_folder, replace};

use crate::files;
use crate::hash;

/// What the cache holds for a task that passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// The output files, from the folder of the project.
    pub(crate) outputs: Vec<String>,
}

/// The cache of one repository on this machine.
pub struct Cache<'sys> {
    sys: &'sys dyn Sys,
    folder: PathBuf,
    repository: String,
}

impl<'sys> Cache<'sys> {
    /// The cache in `folder`, for the repository at `root`.
    #[must_use]
    pub fn new(sys: &'sys dyn Sys, folder: PathBuf, root: &Path) -> Self {
        let repository = hash::bytes(root.to_string_lossy().as_bytes())[..16].to_owned();
        Self {
            sys,
            folder,
            repository,
        }
    }

    /// The folder of the entry of `key`, in `machine/` when `machine` says
    /// that it never leaves this machine.
    fn task_folder(&self, key: &str, machine: bool) -> PathBuf {
        let base = if machine {
            self.folder.join("machine")
        } else {
            self.folder.clone()
        };
        base.join("tasks").join(key)
    }

    /// The entry of `key`, or `None` when the cache has none. A damaged
    /// entry counts as none.
    pub(crate) fn entry(&self, key: &str, machine: bool) -> Option<Entry> {
        let bytes = self
            .sys
            .read(&self.task_folder(key, machine).join("result.json"))
            .ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Keeps that the task with `key` passed, with `outputs`, from the
    /// folder of its project `project`. An output that is not below the
    /// folder of the project is not kept.
    ///
    /// # Errors
    ///
    /// When a file cannot be written.
    pub(crate) fn keep(
        &self,
        key: &str,
        machine: bool,
        project: &Path,
        outputs: &[String],
    ) -> urepo_sys::Result<()> {
        let sys = self.sys;
        let outputs: Vec<String> = outputs
            .iter()
            .filter(|output| stays_below(output))
            .cloned()
            .collect();
        place_folder(sys, &self.task_folder(key, machine), |folder| {
            let copied = files::copy(sys, project, &folder.join("files"), &outputs)?;
            let entry = Entry { outputs: copied };
            let json = serde_json::to_vec(&entry).expect("an entry is JSON");
            sys.write_new(&folder.join("result.json"), &json)?;
            Ok::<(), urepo_sys::Error>(())
        })?;
        Ok(())
    }

    /// Makes each of `outputs` in the folder of the project exactly what the
    /// entry of `key` holds: it removes each output whole, then copies back
    /// the files of the entry that are below it. It writes nothing outside
    /// `outputs`, and it puts back nothing when an output is not below the
    /// folder of the project.
    ///
    /// # Errors
    ///
    /// When a file cannot be removed or copied.
    pub(crate) fn put_back(
        &self,
        key: &str,
        machine: bool,
        entry: &Entry,
        project: &Path,
        outputs: &[String],
    ) -> urepo_sys::Result<bool> {
        if !outputs.iter().all(|output| stays_below(output)) {
            return Ok(false);
        }
        let kept: Vec<String> = entry
            .outputs
            .iter()
            .filter(|file| outputs.iter().any(|output| inside(file, output)))
            .cloned()
            .collect();
        if kept.len() != entry.outputs.len() {
            return Ok(false);
        }
        for output in outputs {
            self.sys.remove(&project.join(output))?;
        }
        files::copy(
            self.sys,
            &self.task_folder(key, machine).join("files"),
            project,
            &kept,
        )?;
        Ok(true)
    }

    fn last_path(&self, task: &TaskName) -> PathBuf {
        self.folder
            .join("last")
            .join(&self.repository)
            .join(&task.project)
            .join(format!("{}.json", task.task))
    }

    fn install_path(&self, workspace: &str) -> PathBuf {
        let name = hash::bytes(workspace.as_bytes());
        self.folder
            .join("machine")
            .join("installs")
            .join(&self.repository)
            .join(&name[..16])
    }

    /// Writes `bytes` at `path`, with the folders above it.
    fn write(&self, path: &Path, bytes: &[u8]) -> urepo_sys::Result<()> {
        if let Some(parent) = path.parent() {
            self.sys.create_folder(parent)?;
        }
        replace(self.sys, path, bytes)
    }
}

impl Results for Cache<'_> {
    fn has<'a>(&'a self, key: &'a str, machine: bool) -> BoxFuture<'a, bool> {
        Box::pin(async move { self.entry(key, machine).is_some() })
    }

    fn restore<'a>(
        &'a self,
        key: &'a str,
        machine: bool,
        folder: &'a Path,
        outputs: &'a [String],
    ) -> BoxFuture<'a, bool> {
        Box::pin(async move {
            self.entry(key, machine).is_some_and(|entry| {
                self.put_back(key, machine, &entry, folder, outputs)
                    .unwrap_or(false)
            })
        })
    }

    fn save<'a>(
        &'a self,
        key: &'a str,
        machine: bool,
        folder: &'a Path,
        outputs: &'a [String],
    ) -> BoxFuture<'a, ()> {
        // A cache that cannot be written never fails a run.
        Box::pin(async move {
            let _kept = self.keep(key, machine, folder, outputs);
        })
    }

    fn last<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Option<Value>> {
        Box::pin(async move {
            let bytes = self.sys.read(&self.last_path(task)).ok()?;
            serde_json::from_slice(&bytes).ok()
        })
    }

    fn set_last<'a>(&'a self, task: &'a TaskName, inputs: &'a Value) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let json = serde_json::to_vec(inputs).expect("a JSON value is JSON");
            let _kept = self.write(&self.last_path(task), &json);
        })
    }

    fn installed<'a>(&'a self, workspace: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let bytes = self.sys.read(&self.install_path(workspace)).ok()?;
            String::from_utf8(bytes).ok()
        })
    }

    fn set_installed<'a>(&'a self, workspace: &'a str, key: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let _kept = self.write(&self.install_path(workspace), key.as_bytes());
        })
    }
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    fn dist() -> Vec<String> {
        vec!["dist".to_owned()]
    }

    #[test]
    fn a_saved_result_puts_its_outputs_back() {
        let mut world = World::new(7);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                assert!(!cache.has("k", /* machine */ false).await);
                cache.save("k", false, Path::new("/repo/c"), &dist()).await;
                sys.remove(Path::new("/repo/c/dist")).unwrap();
                assert_eq!(
                    cache.entry("k", /* machine */ false).unwrap().outputs,
                    ["dist/index.html"]
                );
                assert!(!cache.has("k", /* machine */ true).await);
                assert!(
                    cache
                        .restore("k", false, Path::new("/repo/c"), &dist())
                        .await
                );
            })
            .finished()
            .unwrap();
        assert_eq!(
            world.files().read("/repo/c/dist/index.html"),
            Some(&b"<h1>"[..])
        );
    }

    #[test]
    fn a_restore_makes_each_output_exactly_what_the_result_holds() {
        let mut world = World::new(7);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        world.files_mut().write("/repo/c/index.html", "source");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                cache.save("k", false, Path::new("/repo/c"), &dist()).await;
                replace(sys, Path::new("/repo/c/dist/stale.js"), b"junk").unwrap();
                replace(sys, Path::new("/repo/c/dist/index.html"), b"changed").unwrap();
                assert!(
                    cache
                        .restore("k", false, Path::new("/repo/c"), &dist())
                        .await
                );
            })
            .finished()
            .unwrap();
        assert_eq!(world.files().read("/repo/c/dist/stale.js"), None);
        assert_eq!(
            world.files().read("/repo/c/dist/index.html"),
            Some(&b"<h1>"[..])
        );
        assert_eq!(
            world.files().read("/repo/c/index.html"),
            Some(&b"source"[..])
        );
    }

    #[test]
    fn an_output_outside_the_project_is_never_kept_or_written() {
        let mut world = World::new(7);
        world.files_mut().write("/repo/a/app.py", "mine");
        world.files_mut().write("/repo/c/index.html", "source");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                for outputs in [vec!["../a".to_owned()], vec![".".to_owned()]] {
                    cache.save("k", false, Path::new("/repo/c"), &outputs).await;
                    assert_eq!(
                        cache.entry("k", false).unwrap().outputs,
                        Vec::<String>::new()
                    );
                    assert!(
                        !cache
                            .restore("k", false, Path::new("/repo/c"), &outputs)
                            .await
                    );
                }
            })
            .finished()
            .unwrap();
        assert_eq!(world.files().read("/repo/a/app.py"), Some(&b"mine"[..]));
        assert_eq!(
            world.files().read("/repo/c/index.html"),
            Some(&b"source"[..])
        );
    }

    #[test]
    fn a_damaged_entry_counts_as_none() {
        let mut world = World::new(7);
        world.files_mut().write("/cache/tasks/k/result.json", "{");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                assert!(!cache.has("k", /* machine */ false).await);
            })
            .finished()
            .unwrap();
    }

    #[test]
    fn a_result_of_this_machine_only_lives_apart() {
        let mut world = World::new(7);
        world.files_mut().create_folder("/repo/a");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                cache.save("k", true, Path::new("/repo/a"), &[]).await;
                assert!(cache.has("k", /* machine */ true).await);
                assert!(!cache.has("k", /* machine */ false).await);
            })
            .finished()
            .unwrap();
        assert!(
            world
                .files()
                .read("/cache/machine/tasks/k/result.json")
                .is_some()
        );
    }

    #[test]
    fn an_install_is_kept_by_workspace() {
        let mut world = World::new(7);
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                assert_eq!(cache.installed("c").await, None);
                cache.set_installed("c", "k1").await;
                assert_eq!(cache.installed("c").await.as_deref(), Some("k1"));
                assert_eq!(cache.installed("d").await, None);
            })
            .finished()
            .unwrap();
    }

    #[test]
    fn the_last_inputs_of_a_task_are_kept() {
        let mut world = World::new(7);
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                let task = TaskName::new("a", "test");
                assert_eq!(cache.last(&task).await, None);
                let inputs = serde_json::json!({"command": ["pytest"]});
                cache.set_last(&task, &inputs).await;
                cache.set_last(&task, &inputs).await;
                assert_eq!(cache.last(&task).await, Some(inputs));
            })
            .finished()
            .unwrap();
    }
}
