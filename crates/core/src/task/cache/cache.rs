//! The results of tasks on this machine, in `~/.urepo/cache`.
//!
//! - `tasks/<key>/result.json` says that the task with that key passed, with
//!   each file of its outputs and the hash of its bytes, and
//!   `tasks/<key>/files/` holds those files at their paths from the folder
//!   of the project. The folder appears whole or not at all.
//! - `last/<repository>/<project>/<task>.json` holds the inputs of the last
//!   run of a task that passed, so that the next run can say why it runs.
//! - `machine/` holds what never leaves this machine, and what CI does not
//!   keep between runs: `machine/tasks/<key>/` for a task with `secrets`,
//!   `machine/installs/<repository>/<workspace>` with what the dependencies
//!   of a workspace were installed from, and
//!   `machine/written/<repository>/<project>/<task>.json` with each file
//!   that urepo last put in the outputs of a task, and its hash.
//!
//! urepo never removes or replaces a file of the outputs that it did not put
//! there. A restore that finds anything else in an output puts nothing back,
//! and the task runs.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use urepo_api::path::{join, resolve};
use urepo_api::{Restore, Results, TaskName, TaskResult};
use urepo_sys::{BoxFuture, Found, Put, Sys, place_folder, replace};

use crate::hash;
use crate::output::{self, Against};

/// One file of the outputs of a task, as urepo knows it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Piece {
    /// A file, by the hash of its bytes.
    File {
        /// The hash of its bytes.
        hash: String,
        /// Whether its executable bit is set.
        executable: bool,
    },
    /// A symbolic link, by its target.
    Link {
        /// The target, as the link writes it.
        target: String,
    },
}

/// The files of the outputs of a task, by their paths from the folder of
/// the project.
type Pieces = BTreeMap<String, Piece>;

/// What the cache holds for a task that passed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Entry {
    /// Each file of the outputs. The bytes of each file are in `files/`.
    pub(crate) files: Pieces,
}

/// One file of the outputs on the disk.
struct OnDisk {
    /// Its path from the folder of the project.
    path: String,
    /// What urepo knows of it.
    piece: Piece,
    /// The bytes of a file, and its executable bit.
    bytes: Option<(Vec<u8>, bool)>,
}

/// The cache of one repository on this machine.
pub struct Cache<'sys> {
    sys: &'sys dyn Sys,
    folder: PathBuf,
    root: PathBuf,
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
            root: root.to_path_buf(),
            repository,
        }
    }

    /// The outputs of `result` in their normal form, or the first output
    /// that the rule of outputs refuses on the disk as it is now.
    fn outputs(&self, result: &TaskResult<'_>) -> Result<Vec<String>, String> {
        let against = Against {
            disk: Some((self.sys, &self.root)),
            ..Against::default()
        };
        result
            .outputs
            .iter()
            .map(|written| {
                output::check(&against, result.project, written).map_err(|_| written.clone())
            })
            .collect()
    }

    /// Each file and link of `outputs` of the project in the folder
    /// `project`, read without following a link at any name.
    ///
    /// # Errors
    ///
    /// When a name on the way is a link or a file, or cannot be read.
    fn walk(&self, project: &str, outputs: &[String]) -> urepo_sys::Result<Vec<OnDisk>> {
        let mut found = Vec::new();
        let mut paths: Vec<String> = outputs.iter().rev().cloned().collect();
        while let Some(path) = paths.pop() {
            let at = PathBuf::from(join(project, &path));
            match self.sys.look_below(&self.root, &at)? {
                None => {}
                Some(Found::Folder { entries }) => {
                    paths.extend(entries.iter().rev().map(|entry| join(&path, &entry.name)));
                }
                Some(Found::File { bytes, executable }) => found.push(OnDisk {
                    piece: Piece::File {
                        hash: hash::bytes(&bytes),
                        executable,
                    },
                    path,
                    bytes: Some((bytes, executable)),
                }),
                Some(Found::Link { target }) => found.push(OnDisk {
                    piece: Piece::Link {
                        target: target.to_string_lossy().replace('\\', "/"),
                    },
                    path,
                    bytes: None,
                }),
            }
        }
        Ok(found)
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

    /// Where the files that urepo last put in the outputs of `task` on this
    /// machine are noted.
    fn noted_path(&self, task: &TaskName) -> PathBuf {
        self.folder
            .join("machine")
            .join("written")
            .join(&self.repository)
            .join(&task.project)
            .join(format!("{}.json", task.task))
    }

    /// The files that urepo last put in the outputs of `task`, or `None`
    /// when nothing is noted, or the note is damaged.
    fn noted(&self, task: &TaskName) -> Option<Pieces> {
        let bytes = self.sys.read(&self.noted_path(task)).ok()?;
        serde_json::from_slice(&bytes).ok()
    }

    /// Notes `pieces` as what urepo put in the outputs of `task`.
    fn note(&self, task: &TaskName, pieces: &Pieces) -> urepo_sys::Result<()> {
        let json = serde_json::to_vec(pieces).expect("pieces are JSON");
        self.write(&self.noted_path(task), &json)
    }

    /// Keeps that the task of `result` passed, with its outputs, and notes
    /// each file of them as what urepo put there. It keeps nothing when an
    /// output breaks the rule of outputs, when a name on the way to a file
    /// is a link, or when a link in an output points out of it. A link in
    /// an output is kept as a link, and never followed.
    ///
    /// # Errors
    ///
    /// When a file cannot be read or written, or when it keeps nothing.
    pub(crate) fn keep(&self, result: &TaskResult<'_>) -> urepo_sys::Result<()> {
        let sys = self.sys;
        self.forget(result.task);
        let refused = |path: String, reason: &str| urepo_sys::Error::File {
            action: "keep",
            path: self.root.join(join(result.project, &path)),
            reason: reason.to_owned(),
        };
        let outputs = self
            .outputs(result)
            .map_err(|output| refused(output, "it breaks the rule of outputs"))?;
        let found = self.walk(result.project, &outputs)?;
        for file in &found {
            if let Piece::Link { target } = &file.piece {
                let folder = file.path.rsplit_once('/').map_or(".", |(folder, _)| folder);
                let stays = resolve(folder, target).is_some_and(|resolved| {
                    outputs.iter().any(|output| {
                        output::holds(output, &file.path) && output::holds(output, &resolved)
                    })
                });
                if !stays {
                    return Err(refused(file.path.clone(), "it is a link out of its output"));
                }
            }
        }
        let pieces: Pieces = found
            .iter()
            .map(|file| (file.path.clone(), file.piece.clone()))
            .collect();
        place_folder(
            sys,
            &self.task_folder(result.key, result.machine),
            |folder| {
                for file in &found {
                    if let Some((bytes, executable)) = &file.bytes {
                        let path = folder.join("files").join(&file.path);
                        sys.write_new(&path, bytes)?;
                        if *executable {
                            sys.set_executable(&path, true)?;
                        }
                    }
                }
                let entry = Entry {
                    files: pieces.clone(),
                };
                let json = serde_json::to_vec(&entry).expect("an entry is JSON");
                sys.write_new(&folder.join("result.json"), &json)?;
                Ok::<(), urepo_sys::Error>(())
            },
        )?;
        self.note(result.task, &pieces)
    }

    /// Forgets what urepo put in the outputs of `task`, so that a write
    /// that stops halfway leaves nothing that urepo claims to know.
    fn forget(&self, task: &TaskName) {
        let _gone = self.sys.remove(&self.noted_path(task));
    }

    /// Puts back the outputs of `result`, or says whether it would. Each
    /// file on the disk must be what urepo last put there, or what the
    /// result holds. Anything else blocks the restore, and nothing is
    /// written.
    pub(crate) fn put_back(&self, result: &TaskResult<'_>, write: bool) -> Restore {
        let Some(entry) = self.entry(result.key, result.machine) else {
            return Restore::Missing;
        };
        let blocked = |path: &str| Restore::Blocked {
            path: path.to_owned(),
        };
        let outputs = match self.outputs(result) {
            Ok(outputs) => outputs,
            Err(output) => return blocked(&output),
        };
        let held = |path: &str| outputs.iter().any(|output| output::holds(output, path));
        if !entry.files.keys().all(|path| held(path)) {
            return Restore::Missing;
        }
        let found = match self.walk(result.project, &outputs) {
            Ok(found) => found,
            Err(_) => return blocked(outputs.first().map_or(".", String::as_str)),
        };
        let noted = self.noted(result.task).unwrap_or_default();
        for file in &found {
            let explained = noted.get(&file.path) == Some(&file.piece)
                || entry.files.get(&file.path) == Some(&file.piece);
            if !explained {
                return blocked(&file.path);
            }
        }
        if !write {
            return Restore::Done;
        }
        self.forget(result.task);
        let files = self.task_folder(result.key, result.machine).join("files");
        for file in &found {
            if !entry.files.contains_key(&file.path)
                && self
                    .sys
                    .remove_below(&self.root, Path::new(&join(result.project, &file.path)))
                    .is_err()
            {
                return blocked(&file.path);
            }
        }
        for (path, piece) in &entry.files {
            if found
                .iter()
                .any(|file| &file.path == path && &file.piece == piece)
            {
                continue;
            }
            let at = PathBuf::from(join(result.project, path));
            let put = match piece {
                Piece::File { executable, .. } => match self.sys.read(&files.join(path)) {
                    Ok(bytes) => self.sys.put_below(
                        &self.root,
                        &at,
                        Put::File {
                            bytes: &bytes,
                            executable: *executable,
                        },
                    ),
                    Err(error) => Err(error),
                },
                Piece::Link { target } => self.sys.put_below(
                    &self.root,
                    &at,
                    Put::Link {
                        target: Path::new(target),
                    },
                ),
            };
            if put.is_err() {
                return blocked(path);
            }
        }
        // A note that cannot be written leaves the outputs unexplained, so the next run runs the task.
        let _noted = self.note(result.task, &entry.files);
        Restore::Done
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
    fn restore<'a>(&'a self, result: &'a TaskResult<'a>, write: bool) -> BoxFuture<'a, Restore> {
        Box::pin(async move { self.put_back(result, write) })
    }

    fn save<'a>(&'a self, result: &'a TaskResult<'a>) -> BoxFuture<'a, ()> {
        // A cache that cannot be written never fails a run.
        Box::pin(async move {
            let _kept = self.keep(result);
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

    /// The result of `c:build` with `outputs`, under the key `key`.
    fn build<'a>(task: &'a TaskName, key: &'a str, outputs: &'a [String]) -> TaskResult<'a> {
        TaskResult {
            task,
            key,
            machine: false,
            project: "c",
            outputs,
        }
    }

    #[test]
    fn a_saved_result_puts_its_outputs_back() {
        let mut world = World::new(7);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                let outputs = dist();
                let result = build(&task, "k", &outputs);
                assert!(cache.entry("k", /* machine */ false).is_none());
                cache.save(&result).await;
                sys.remove(Path::new("/repo/c/dist")).unwrap();
                let entry = cache.entry("k", /* machine */ false).unwrap();
                let kept: Vec<&String> = entry.files.keys().collect();
                assert_eq!(kept, ["dist/index.html"]);
                assert!(cache.entry("k", /* machine */ true).is_none());
                assert_eq!(
                    cache.restore(&result, /* write */ true).await,
                    Restore::Done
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
    fn a_restore_replaces_only_what_urepo_put_there() {
        let mut world = World::new(7);
        world.files_mut().write("/repo/c/dist/index.html", "<h1>");
        world.files_mut().write("/repo/c/index.html", "source");
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                let outputs = dist();
                let first = build(&task, "k1", &outputs);
                cache.save(&first).await;
                replace(sys, Path::new("/repo/c/dist/index.html"), b"<h2>").unwrap();
                replace(sys, Path::new("/repo/c/dist/old.js"), b"made").unwrap();
                let second = build(&task, "k2", &outputs);
                cache.save(&second).await;
                assert_eq!(cache.restore(&first, /* write */ true).await, Restore::Done);
                assert_eq!(
                    sys.read(Path::new("/repo/c/dist/index.html")).unwrap(),
                    b"<h1>"
                );
                assert!(
                    sys.metadata(Path::new("/repo/c/dist/old.js"))
                        .unwrap()
                        .is_none()
                );
                replace(sys, Path::new("/repo/c/dist/mine.txt"), b"mine").unwrap();
                assert_eq!(
                    cache.restore(&second, /* write */ true).await,
                    Restore::Blocked {
                        path: "dist/mine.txt".to_owned()
                    }
                );
                replace(sys, Path::new("/repo/c/dist/index.html"), b"edited").unwrap();
                sys.remove(Path::new("/repo/c/dist/mine.txt")).unwrap();
                assert_eq!(
                    cache.restore(&second, /* write */ false).await,
                    Restore::Blocked {
                        path: "dist/index.html".to_owned()
                    }
                );
            })
            .finished()
            .unwrap();
        assert_eq!(
            world.files().read("/repo/c/dist/index.html"),
            Some(&b"edited"[..])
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
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                for outputs in [vec!["../a".to_owned()], vec![".".to_owned()]] {
                    let result = build(&task, "k", &outputs);
                    cache.save(&result).await;
                    assert_eq!(cache.entry("k", /* machine */ false), None);
                    assert_eq!(
                        cache.restore(&result, /* write */ true).await,
                        Restore::Missing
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
                assert!(cache.entry("k", /* machine */ false).is_none());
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
                let task = TaskName::new("a", "setup");
                let result = TaskResult {
                    task: &task,
                    key: "k",
                    machine: true,
                    project: "a",
                    outputs: &[],
                };
                cache.save(&result).await;
                assert!(cache.entry("k", /* machine */ true).is_some());
                assert!(cache.entry("k", /* machine */ false).is_none());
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
