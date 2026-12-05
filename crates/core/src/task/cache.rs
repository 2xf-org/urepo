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
use urepo_api::TaskName;
use urepo_sys::{Sys, place_folder, replace};

use crate::files;
use crate::hash;
use crate::task::inputs::Inputs;

/// What the cache holds for a task that passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// The output files, from the folder of the project.
    pub(crate) outputs: Vec<String>,
}

/// The cache of one repository on this machine.
pub(crate) struct Cache<'sys> {
    sys: &'sys dyn Sys,
    folder: PathBuf,
    repository: String,
}

impl<'sys> Cache<'sys> {
    /// The cache in `folder`, for the repository at `root`.
    pub(crate) fn new(sys: &'sys dyn Sys, folder: PathBuf, root: &Path) -> Self {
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
    /// folder of its project `project`.
    ///
    /// # Errors
    ///
    /// When a file cannot be written.
    pub(crate) fn save(
        &self,
        key: &str,
        machine: bool,
        project: &Path,
        outputs: &[String],
    ) -> urepo_sys::Result<()> {
        let sys = self.sys;
        place_folder(sys, &self.task_folder(key, machine), |folder| {
            let copied = files::copy(sys, project, &folder.join("files"), outputs)?;
            let entry = Entry { outputs: copied };
            let json = serde_json::to_vec(&entry).expect("an entry is JSON");
            sys.write_new(&folder.join("result.json"), &json)?;
            Ok::<(), urepo_sys::Error>(())
        })?;
        Ok(())
    }

    /// Puts the outputs of the entry of `key` back in the folder of the
    /// project, in place of what is there.
    ///
    /// # Errors
    ///
    /// When a file cannot be copied.
    pub(crate) fn restore(
        &self,
        key: &str,
        machine: bool,
        entry: &Entry,
        project: &Path,
    ) -> urepo_sys::Result<()> {
        for output in &entry.outputs {
            self.sys.remove(&project.join(output))?;
        }
        files::copy(
            self.sys,
            &self.task_folder(key, machine).join("files"),
            project,
            &entry.outputs,
        )?;
        Ok(())
    }

    fn last_path(&self, task: &TaskName) -> PathBuf {
        self.folder
            .join("last")
            .join(&self.repository)
            .join(&task.project)
            .join(format!("{}.json", task.task))
    }

    /// The inputs of the last run of `task` that passed.
    pub(crate) fn last(&self, task: &TaskName) -> Option<Inputs> {
        let bytes = self.sys.read(&self.last_path(task)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Keeps `inputs` as those of the last run of `task` that passed.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub(crate) fn set_last(&self, task: &TaskName, inputs: &Inputs) -> urepo_sys::Result<()> {
        let path = self.last_path(task);
        if let Some(parent) = path.parent() {
            self.sys.create_folder(parent)?;
        }
        let json = serde_json::to_vec(inputs).expect("inputs are JSON");
        replace(self.sys, &path, &json)
    }

    fn install_path(&self, workspace: &str) -> PathBuf {
        let name = hash::bytes(workspace.as_bytes());
        self.folder
            .join("machine")
            .join("installs")
            .join(&self.repository)
            .join(&name[..16])
    }

    /// What the dependencies of the workspace `workspace` were last installed
    /// from on this machine, or `None` when they were never installed.
    pub(crate) fn installed(&self, workspace: &str) -> Option<String> {
        let bytes = self.sys.read(&self.install_path(workspace)).ok()?;
        String::from_utf8(bytes).ok()
    }

    /// Keeps that the dependencies of `workspace` were installed from `key`.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub(crate) fn set_installed(&self, workspace: &str, key: &str) -> urepo_sys::Result<()> {
        let path = self.install_path(workspace);
        if let Some(parent) = path.parent() {
            self.sys.create_folder(parent)?;
        }
        replace(self.sys, &path, key.as_bytes())
    }
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    #[test]
    fn a_saved_result_puts_its_outputs_back() {
        let mut world = World::new(7);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                assert_eq!(cache.entry("k", /* machine */ false), None);
                cache
                    .save("k", false, Path::new("/repo/c"), &["dist".to_owned()])
                    .unwrap();
                sys.remove(Path::new("/repo/c/dist")).unwrap();
                let entry = cache.entry("k", /* machine */ false).unwrap();
                assert_eq!(entry.outputs, ["dist/index.html"]);
                assert_eq!(cache.entry("k", /* machine */ true), None);
                cache
                    .restore("k", false, &entry, Path::new("/repo/c"))
                    .unwrap();
            })
            .finished()
            .unwrap();
        assert_eq!(
            world.files().read("/repo/c/dist/index.html"),
            Some(&b"<h1>"[..])
        );
    }

    #[test]
    fn a_damaged_entry_counts_as_none() {
        let mut world = World::new(7);
        world.files_mut().write("/cache/tasks/k/result.json", "{");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                assert_eq!(cache.entry("k", /* machine */ false), None);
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
                cache.save("k", true, Path::new("/repo/a"), &[]).unwrap();
                assert!(cache.entry("k", /* machine */ true).is_some());
                assert_eq!(cache.entry("k", /* machine */ false), None);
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
                assert_eq!(cache.installed("c"), None);
                cache.set_installed("c", "k1").unwrap();
                assert_eq!(cache.installed("c").as_deref(), Some("k1"));
                assert_eq!(cache.installed("d"), None);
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
                assert_eq!(cache.last(&task), None);
                let inputs = Inputs {
                    command: vec!["pytest".to_owned()],
                    ..Inputs::default()
                };
                cache.set_last(&task, &inputs).unwrap();
                cache.set_last(&task, &inputs).unwrap();
                assert_eq!(cache.last(&task), Some(inputs));
            })
            .finished()
            .unwrap();
    }
}
