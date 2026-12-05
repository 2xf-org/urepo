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
//!   `machine/written/<repository>/<project>/<task>.json`, the record of
//!   each file that urepo put in the outputs of a task, with its hash.
//!
//! A file in an output is urepo's only when a run of the task made or
//! changed it, or when a restore put it there. urepo never removes or
//! replaces any other file. A restore that finds one puts nothing back,
//! and the task runs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use urepo_api::path::{inside, join, resolve};
use urepo_api::{Listing, Restore, Results, TaskName, TaskResult};
use urepo_sys::{BoxFuture, Found, Put, Sys, place_folder, replace};

use crate::hash;
use crate::output::{self, Against};

/// One file of the outputs of a task, as urepo knows it.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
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

/// The files that urepo put in the outputs of one task, with what it put
/// there. A restore that stops halfway leaves two pieces for a path: what
/// was there, and what the restore puts there.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Record {
    /// The task, such as `c:gen`.
    task: String,
    /// Each file, by its path from the folder of the project.
    files: BTreeMap<String, BTreeSet<Piece>>,
}

impl Record {
    /// The record of `task` that holds `pieces`.
    fn of(task: &TaskName, pieces: &Pieces) -> Self {
        Self {
            task: task.to_string(),
            files: pieces
                .iter()
                .map(|(path, piece)| (path.clone(), BTreeSet::from([piece.clone()])))
                .collect(),
        }
    }

    /// Whether urepo put `piece` at `path`.
    fn holds(&self, path: &str, piece: &Piece) -> bool {
        self.files
            .get(path)
            .is_some_and(|pieces| pieces.contains(piece))
    }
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
    /// `project`, read one at a time without following a link at any name.
    ///
    /// # Errors
    ///
    /// When a name on the way is a link or a file, when a folder holds a
    /// folder of git, or when a file cannot be read.
    fn walk(&self, project: &str, outputs: &[String]) -> urepo_sys::Result<Pieces> {
        let mut found = Pieces::new();
        let mut paths: Vec<String> = outputs.iter().rev().cloned().collect();
        while let Some(path) = paths.pop() {
            let at = PathBuf::from(join(project, &path));
            match self.sys.look_below(&self.root, &at)? {
                None => {}
                Some(Found::Folder { entries }) => {
                    if entries
                        .iter()
                        .any(|entry| entry.name.eq_ignore_ascii_case(".git"))
                    {
                        return Err(urepo_sys::Error::File {
                            action: "read",
                            path: self.root.join(&at),
                            reason: "it holds a git repository".to_owned(),
                        });
                    }
                    paths.extend(entries.iter().rev().map(|entry| join(&path, &entry.name)));
                }
                Some(Found::File { bytes, executable }) => {
                    let hash = hash::bytes(&bytes);
                    found.insert(path, Piece::File { hash, executable });
                }
                Some(Found::Link { target }) => {
                    let target = target.to_string_lossy().replace('\\', "/");
                    found.insert(path, Piece::Link { target });
                }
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

    /// The entry of `result`, when each of its paths is a path in normal
    /// form in one of `outputs`, and no two of its paths are one name on a
    /// disk that folds case or Unicode form. Any other entry is damaged,
    /// and counts as none.
    fn sound_entry(&self, result: &TaskResult<'_>, outputs: &[String]) -> Option<Entry> {
        let entry = self.entry(result.key, result.machine)?;
        let mut folded = BTreeSet::new();
        let sound = entry.files.keys().all(|path| {
            let normal = output::check(&Against::default(), ".", path).ok();
            normal.as_deref() == Some(path.as_str())
                && outputs.iter().any(|output| inside(path, output))
                && folded.insert(output::fold(path))
        });
        sound.then_some(entry)
    }

    /// Where the record of `task` is.
    fn record_path(&self, task: &TaskName) -> PathBuf {
        self.folder
            .join("machine")
            .join("written")
            .join(&self.repository)
            .join(&task.project)
            .join(format!("{}.json", task.task))
    }

    /// The record of `task`. A missing or damaged record, or the record of
    /// another task, holds nothing.
    fn record(&self, task: &TaskName) -> Record {
        let bytes = self.sys.read(&self.record_path(task)).ok();
        bytes
            .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
            .filter(|record| record.task == task.to_string())
            .unwrap_or_default()
    }

    /// Writes `record` for `task`, in one step.
    fn set_record(&self, task: &TaskName, record: &Record) -> urepo_sys::Result<()> {
        let json = serde_json::to_vec(record).expect("a record is JSON");
        self.write(&self.record_path(task), &json)
    }

    /// The files of the outputs of `result` before its task runs.
    fn listing(&self, result: &TaskResult<'_>) -> Option<Listing> {
        let outputs = self.outputs(result).ok()?;
        let found = self.walk(result.project, &outputs).ok()?;
        Some(Listing {
            files: found
                .iter()
                .map(|(path, piece)| (path.clone(), self.listed(result.project, path, piece)))
                .collect(),
        })
    }

    /// `piece` at `path` of the project in the folder `project`, as a
    /// [`Listing`] holds it: what it is, and when it last changed. So a
    /// file that a task writes again with the same bytes counts as made by
    /// the task.
    fn listed(&self, project: &str, path: &str, piece: &Piece) -> String {
        let at = self.root.join(join(project, path));
        let modified = self
            .sys
            .metadata(&at)
            .ok()
            .flatten()
            .map(|found| found.modified);
        let piece = serde_json::to_string(piece).expect("a piece is JSON");
        format!("{piece} {modified:?}")
    }

    /// Records as urepo's each file of the outputs of `result` that is new
    /// or changed since `before`, and each that urepo put there and that is
    /// unchanged. No other file is recorded.
    ///
    /// # Errors
    ///
    /// When an output breaks the rule of outputs, or a file cannot be read
    /// or the record written.
    fn record_run(&self, result: &TaskResult<'_>, before: &Listing) -> urepo_sys::Result<()> {
        let refused = |reason: &str| urepo_sys::Error::File {
            action: "record",
            path: self.root.join(result.project),
            reason: reason.to_owned(),
        };
        let outputs = self
            .outputs(result)
            .map_err(|_| refused("an output breaks the rule of outputs"))?;
        let found = self.walk(result.project, &outputs)?;
        let record = self.record(result.task);
        let ours: Pieces = found
            .into_iter()
            .filter(|(path, piece)| {
                before.files.get(path) != Some(&self.listed(result.project, path, piece))
                    || record.holds(path, piece)
            })
            .collect();
        self.set_record(result.task, &Record::of(result.task, &ours))
    }

    /// Records the files of the outputs of `result` as [`Self::record_run`]
    /// does, and keeps that the task passed, with each file that the record
    /// holds. It keeps nothing when the record cannot be written, when an output breaks the rule of outputs, when a name on the
    /// way to a file is a link, when a link in an output points out of it,
    /// or when a file changes while it is kept. A link in an output is kept
    /// as a link, and never followed.
    ///
    /// # Errors
    ///
    /// When a file cannot be read or written, or when it keeps nothing.
    pub(crate) fn keep(&self, result: &TaskResult<'_>, before: &Listing) -> urepo_sys::Result<()> {
        let sys = self.sys;
        let refused = |path: &str, reason: &str| urepo_sys::Error::File {
            action: "keep",
            path: self.root.join(join(result.project, path)),
            reason: reason.to_owned(),
        };
        let outputs = self
            .outputs(result)
            .map_err(|output| refused(&output, "it breaks the rule of outputs"))?;
        self.record_run(result, before)?;
        let record = self.record(result.task);
        let pieces: Pieces = self
            .walk(result.project, &outputs)?
            .into_iter()
            .filter(|(path, piece)| record.holds(path, piece))
            .collect();
        for (path, piece) in &pieces {
            if let Piece::Link { target } = piece {
                let folder = path.rsplit_once('/').map_or(".", |(folder, _)| folder);
                let stays = resolve(folder, target).is_some_and(|resolved| {
                    outputs
                        .iter()
                        .any(|output| inside(path, output) && inside(&resolved, output))
                });
                if !stays {
                    return Err(refused(path, "it is a link out of its output"));
                }
            }
        }
        place_folder(
            sys,
            &self.task_folder(result.key, result.machine),
            |folder| {
                for (path, piece) in &pieces {
                    let Piece::File { hash, executable } = piece else {
                        continue;
                    };
                    let at = PathBuf::from(join(result.project, path));
                    let Some(Found::File { bytes, .. }) = sys.look_below(&self.root, &at)? else {
                        return Err(refused(path, "it changed while urepo kept it"));
                    };
                    if hash::bytes(&bytes) != *hash {
                        return Err(refused(path, "it changed while urepo kept it"));
                    }
                    let kept = folder.join("files").join(path);
                    sys.write_new(&kept, &bytes)?;
                    if *executable {
                        sys.set_executable(&kept, true)?;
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
        Ok(())
    }

    /// Puts back the outputs of `result`, or says whether it would. Each
    /// file on the disk must be one that the record of the task holds, with
    /// the content that it holds. Anything else blocks the restore, and
    /// nothing is written. A file of the entry whose bytes do not match
    /// its hash stops the restore, and the entry counts as missing.
    pub(crate) fn put_back(&self, result: &TaskResult<'_>, write: bool) -> Restore {
        let blocked = |path: &str| Restore::Blocked {
            path: path.to_owned(),
        };
        if self.entry(result.key, result.machine).is_none() {
            return Restore::Missing;
        }
        let outputs = match self.outputs(result) {
            Ok(outputs) => outputs,
            Err(output) => return blocked(&output),
        };
        let Some(entry) = self.sound_entry(result, &outputs) else {
            return Restore::Missing;
        };
        let found = match self.walk(result.project, &outputs) {
            Ok(found) => found,
            Err(_) => return blocked(outputs.first().map_or(".", String::as_str)),
        };
        let mut record = self.record(result.task);
        if let Some((path, _)) = found
            .iter()
            .find(|(path, piece)| !record.holds(path, piece))
        {
            return blocked(path);
        }
        if !write {
            return Restore::Done;
        }
        for (path, piece) in &entry.files {
            record
                .files
                .entry(path.clone())
                .or_default()
                .insert(piece.clone());
        }
        // A restore that stops halfway leaves each path with what was there or what the entry holds, and the record names both.
        if self.set_record(result.task, &record).is_err() {
            return blocked(outputs.first().map_or(".", String::as_str));
        }
        for path in found.keys() {
            if !entry.files.contains_key(path)
                && self
                    .sys
                    .remove_below(&self.root, Path::new(&join(result.project, path)))
                    .is_err()
            {
                return blocked(path);
            }
        }
        let files = self.task_folder(result.key, result.machine).join("files");
        for (path, piece) in &entry.files {
            if found.get(path) == Some(piece) {
                continue;
            }
            let at = PathBuf::from(join(result.project, path));
            let put = match piece {
                Piece::File { hash, executable } => {
                    let Ok(bytes) = self.sys.read(&files.join(path)) else {
                        return Restore::Missing;
                    };
                    if hash::bytes(&bytes) != *hash {
                        return Restore::Missing;
                    }
                    self.sys.put_below(
                        &self.root,
                        &at,
                        Put::File {
                            bytes: &bytes,
                            executable: *executable,
                        },
                    )
                }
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
        // A record that cannot be written keeps both pieces of each path, and each is urepo's.
        let _recorded = self.set_record(result.task, &Record::of(result.task, &entry.files));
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

    fn list<'a>(&'a self, result: &'a TaskResult<'a>) -> BoxFuture<'a, Option<Listing>> {
        Box::pin(async move { self.listing(result) })
    }

    fn claim<'a>(&'a self, result: &'a TaskResult<'a>, before: &'a Listing) -> BoxFuture<'a, ()> {
        // A record that cannot be written leaves the files of the run unclaimed, so they block a restore.
        Box::pin(async move {
            let _recorded = self.record_run(result, before);
        })
    }

    fn save<'a>(&'a self, result: &'a TaskResult<'a>, before: &'a Listing) -> BoxFuture<'a, ()> {
        // A cache that cannot be written never fails a run.
        Box::pin(async move {
            let _kept = self.keep(result, before);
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

    /// Runs `c:build` under `key` as urepo does: lists its outputs, lets
    /// `task` write, and saves.
    async fn ran(cache: &Cache<'_>, result: &TaskResult<'_>, task: impl FnOnce()) {
        let before = cache.list(result).await.unwrap();
        task();
        cache.save(result, &before).await;
    }

    #[test]
    fn a_saved_result_puts_its_outputs_back() {
        let mut world = World::new(7);
        world.files_mut().create_folder("/repo/c");
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                let outputs = dist();
                let result = build(&task, "k", &outputs);
                assert!(cache.entry("k", /* machine */ false).is_none());
                ran(&cache, &result, || {
                    replace(sys, Path::new("/repo/c/dist/index.html"), b"<h1>").unwrap();
                })
                .await;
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
        world.files_mut().write("/repo/c/index.html", "source");
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                let outputs = dist();
                let first = build(&task, "k1", &outputs);
                ran(&cache, &first, || {
                    replace(sys, Path::new("/repo/c/dist/index.html"), b"<h1>").unwrap();
                })
                .await;
                let second = build(&task, "k2", &outputs);
                ran(&cache, &second, || {
                    replace(sys, Path::new("/repo/c/dist/index.html"), b"<h2>").unwrap();
                    replace(sys, Path::new("/repo/c/dist/old.js"), b"made").unwrap();
                })
                .await;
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
    fn a_file_that_was_in_an_output_before_the_run_is_never_kept_or_replaced() {
        let mut world = World::new(7);
        world.files_mut().write("/repo/c/dist/mine.txt", "v1");
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                let outputs = dist();
                let first = build(&task, "k1", &outputs);
                ran(&cache, &first, || {
                    replace(sys, Path::new("/repo/c/dist/made.txt"), b"1").unwrap();
                })
                .await;
                let kept: Vec<String> = cache
                    .entry("k1", false)
                    .unwrap()
                    .files
                    .into_keys()
                    .collect();
                assert_eq!(kept, ["dist/made.txt"]);
                replace(sys, Path::new("/repo/c/dist/mine.txt"), b"v2").unwrap();
                let second = build(&task, "k2", &outputs);
                ran(&cache, &second, || {
                    replace(sys, Path::new("/repo/c/dist/made.txt"), b"2").unwrap();
                })
                .await;
                assert_eq!(
                    cache.restore(&first, /* write */ true).await,
                    Restore::Blocked {
                        path: "dist/mine.txt".to_owned()
                    }
                );
                sys.remove(Path::new("/repo/c/dist/mine.txt")).unwrap();
                assert_eq!(cache.restore(&first, /* write */ true).await, Restore::Done);
            })
            .finished()
            .unwrap();
        assert_eq!(world.files().read("/repo/c/dist/made.txt"), Some(&b"1"[..]));
    }

    #[test]
    fn a_record_that_is_missing_damaged_or_of_another_task_blocks_the_restore() {
        for damage in ["missing", "damaged", "another"] {
            let mut world = World::new(7);
            world.files_mut().create_folder("/repo/c");
            let task = TaskName::new("c", "build");
            let other = TaskName::new("d", "build");
            world
                .run(async |sys| {
                    let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                    let outputs = dist();
                    let result = build(&task, "k", &outputs);
                    ran(&cache, &result, || {
                        replace(sys, Path::new("/repo/c/dist/made.txt"), b"1").unwrap();
                    })
                    .await;
                    let record = cache.record_path(&task);
                    match damage {
                        "missing" => sys.remove(&record).unwrap(),
                        "damaged" => replace(sys, &record, b"{").unwrap(),
                        _ => {
                            let pieces = cache.entry("k", false).unwrap().files;
                            let json = serde_json::to_vec(&Record::of(&other, &pieces)).unwrap();
                            replace(sys, &record, &json).unwrap();
                        }
                    }
                    assert_eq!(
                        cache.restore(&result, /* write */ true).await,
                        Restore::Blocked {
                            path: "dist/made.txt".to_owned()
                        },
                        "{damage}"
                    );
                })
                .finished()
                .unwrap();
        }
    }

    #[test]
    fn a_file_of_an_entry_whose_bytes_do_not_match_is_never_put_back() {
        let mut world = World::new(7);
        world.files_mut().create_folder("/repo/c");
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                let outputs = dist();
                let result = build(&task, "k", &outputs);
                ran(&cache, &result, || {
                    replace(sys, Path::new("/repo/c/dist/made.txt"), b"1").unwrap();
                })
                .await;
                sys.remove(Path::new("/repo/c/dist")).unwrap();
                replace(sys, Path::new("/cache/tasks/k/files/dist/made.txt"), b"bad").unwrap();
                assert_eq!(
                    cache.restore(&result, /* write */ true).await,
                    Restore::Missing
                );
                assert!(
                    sys.metadata(Path::new("/repo/c/dist/made.txt"))
                        .unwrap()
                        .is_none()
                );
            })
            .finished()
            .unwrap();
    }

    #[test]
    fn an_entry_with_a_path_that_leaves_its_output_or_folds_into_another_is_damaged() {
        for files in [
            r#"{"gen/../../d/user.txt": {"link": {"target": "x"}}}"#,
            r#"{"dist/A.txt": {"link": {"target": "x"}}, "dist/a.txt": {"link": {"target": "y"}}}"#,
            r#"{"other/a.txt": {"link": {"target": "x"}}}"#,
        ] {
            let mut world = World::new(7);
            world.files_mut().create_folder("/repo/c");
            world.files_mut().write(
                "/cache/tasks/k/result.json",
                format!(r#"{{"files": {files}}}"#),
            );
            let task = TaskName::new("c", "build");
            world
                .run(async |sys| {
                    let cache = Cache::new(sys, PathBuf::from("/cache"), Path::new("/repo"));
                    let outputs = dist();
                    assert!(cache.entry("k", false).is_some(), "{files}");
                    assert_eq!(
                        cache
                            .restore(&build(&task, "k", &outputs), /* write */ true)
                            .await,
                        Restore::Missing,
                        "{files}"
                    );
                })
                .finished()
                .unwrap();
        }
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
                    cache.save(&result, &Listing::default()).await;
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
                cache.save(&result, &Listing::default()).await;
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
