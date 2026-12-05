//! The results of tasks: the cache of this machine, and the bucket of
//! `[cache]` in front of it.
//!
//! A file in an output is urepo's only when a run of the task made or
//! changed it, or when a restore put it there. The record of the task says
//! which. urepo never removes or replaces any other file. A restore that
//! finds one puts nothing back, and the task runs. A restore checks every
//! file that it would put back before it writes the first one, so it puts
//! back exactly the saved bytes and permission bits, or nothing.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use urepo_api::path::join;
use urepo_api::{Bucket, Listing, Restore, Results, TaskName, TaskResult};
use urepo_sys::{BoxFuture, Found, Put, Sys};

use crate::output::{self, Against};
use crate::task::cache::clone;
use crate::task::cache::entry::{self, Entry, Folders, Piece, Pieces};
use crate::task::cache::folder::{Folder, Side};
use crate::task::cache::shared::Shared;
use crate::task::cache::trim::{self, DAY};
use crate::task::cache::walk::{self, Stopped, Walked, walk};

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

/// The warning of a result that urepo cannot put back, because it is
/// damaged, is the result of other inputs, or holds a file that urepo does
/// not put back.
const DAMAGED: &str = "a cached result is damaged or belongs to other inputs, so urepo runs its task again\n  fix: nothing, unless it happens again: then remove ~/.urepo/cache, or check the bucket of [cache]";

/// The cache of one repository.
pub struct Cache<'cache> {
    sys: &'cache dyn Sys,
    folder: Folder<'cache>,
    root: PathBuf,
    shared: Option<Shared<'cache>>,
    warnings: Mutex<Vec<String>>,
    /// The name of the clone, read on first use.
    clone: OnceLock<urepo_sys::Result<Option<String>>>,
}

/// Why a save kept nothing.
enum Unkept {
    /// The outputs hold something that urepo does not keep, which the run
    /// reports itself.
    Outputs,
    /// The outputs hold the file `0`, which urepo cannot put back on every
    /// disk.
    Unfit(String),
    /// The cache of this machine cannot be written.
    Disk(urepo_sys::Error),
}

impl From<urepo_sys::Error> for Unkept {
    fn from(error: urepo_sys::Error) -> Self {
        Self::Disk(error)
    }
}

impl<'cache> Cache<'cache> {
    /// The cache in `folder`, for the repository at `root`, with no bucket.
    #[must_use]
    pub fn new(sys: &'cache dyn Sys, folder: PathBuf, root: &Path) -> Self {
        Self {
            sys,
            folder: Folder::new(sys, folder),
            root: root.to_path_buf(),
            shared: None,
            warnings: Mutex::new(Vec::new()),
            clone: OnceLock::new(),
        }
    }

    /// The same cache, with `bucket` at `address` in front of it. The run
    /// writes the bucket only when `writes` says so.
    #[must_use]
    pub fn with_bucket(
        mut self,
        bucket: Box<dyn Bucket + 'cache>,
        address: String,
        writes: bool,
    ) -> Self {
        self.shared = Some(Shared::new(bucket, address, writes));
        self
    }

    /// Keeps `warning` to show one time after the run.
    pub(crate) fn warn(&self, warning: String) {
        let mut warnings = self
            .warnings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if !warnings.contains(&warning) {
            warnings.push(warning);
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

    /// Where the record of `task` is, in the folder: one for each path of
    /// the root and each clone at that path.
    ///
    /// # Errors
    ///
    /// When the name of the clone cannot be read or written.
    fn record_path(&self, task: &TaskName) -> urepo_sys::Result<PathBuf> {
        let root = self.root.to_string_lossy();
        let clone = self
            .clone
            .get_or_init(|| clone::name(self.sys, &self.root))
            .clone()?;
        let name = match &clone {
            Some(clone) => entry::name(&[&root, clone, &task.project, &task.task]),
            None => entry::name(&[&root, &task.project, &task.task]),
        };
        Ok(Path::new("machine/written").join(format!("{name}.json")))
    }

    /// The record of `task`. A missing or damaged record, the record of
    /// another task, or one of a clone that urepo cannot name, holds
    /// nothing.
    fn record(&self, task: &TaskName) -> Record {
        self.record_path(task)
            .ok()
            .and_then(|path| self.folder.read(&path))
            .and_then(|bytes| serde_json::from_slice::<Record>(&bytes).ok())
            .filter(|record| record.task == task.to_string())
            .unwrap_or_default()
    }

    /// Writes `record` for `task`, in one step.
    fn set_record(&self, task: &TaskName, record: &Record) -> urepo_sys::Result<()> {
        let json = serde_json::to_vec(record).expect("a record is JSON");
        let path = self.record_path(task)?;
        self.folder.open()?;
        self.folder.write(&path, &json)
    }

    /// The files of the outputs of `result` before its task runs.
    fn listing(&self, result: &TaskResult<'_>) -> Option<Listing> {
        let outputs = self.outputs(result).ok()?;
        let walked = walk(self.sys, &self.root, result.project, &outputs).ok()?;
        Some(Listing {
            files: walked
                .files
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
    /// unchanged. No other file is recorded. It returns the outputs in
    /// their normal form, and the files that the record holds.
    fn record_run(
        &self,
        result: &TaskResult<'_>,
        before: &Listing,
    ) -> Result<(Vec<String>, Pieces, Folders), Unkept> {
        let outputs = self.outputs(result).map_err(|_| Unkept::Outputs)?;
        let walked =
            walk(self.sys, &self.root, result.project, &outputs).map_err(|_| Unkept::Outputs)?;
        let folders = walked.folders;
        let record = self.record(result.task);
        let ours: Pieces = walked
            .files
            .into_iter()
            .filter(|(path, piece)| {
                before.files.get(path) != Some(&self.listed(result.project, path, piece))
                    || record.holds(path, piece)
            })
            .collect();
        self.set_record(result.task, &Record::of(result.task, &ours))?;
        Ok((outputs, ours, folders))
    }

    /// Records the files of the outputs of `result` as
    /// [`Self::record_run`] does, and keeps the result with the files that
    /// the record holds. The bucket gets it too, when this run writes the
    /// bucket and the result can leave this machine. It keeps nothing when
    /// a file changes while it is kept, or when the result is one that
    /// urepo cannot put back.
    async fn keep(&self, result: &TaskResult<'_>, before: &Listing) -> Result<(), Unkept> {
        let side = Side::of(result.machine);
        let (outputs, ours, folders) = self.record_run(result, before)?;
        for (path, piece) in &ours {
            if let Piece::File { .. } = piece {
                let at = PathBuf::from(join(result.project, path));
                let kept = self.folder.keep_file(side, &self.root, &at)?;
                let same = matches!(
                    (&kept, piece),
                    (Some((hash, mode)), Piece::File { hash: was, mode: had }) if hash == was && mode == had
                );
                if !same {
                    return Err(Unkept::Outputs);
                }
            }
        }
        let kept = Entry::new(result.key, ours, folders);
        if let Some(path) = kept.unfit(&outputs) {
            return Err(Unkept::Unfit(path));
        }
        let name = entry::name(&[result.key]);
        self.folder.write_entry(side, &name, &kept)?;
        if side == Side::Shared
            && let Some(shared) = &self.shared
            && shared.writes()
        {
            self.share(shared, &name, &kept).await;
        }
        trim::trim(self.sys, &self.folder);
        Ok(())
    }

    /// Puts `kept` in the bucket as the entry `name`: first each file, then
    /// the entry, so that a reader of the bucket sees a whole entry or none.
    async fn share(&self, shared: &Shared<'_>, name: &str, kept: &Entry) {
        let entry_name = format!("tasks/{name}.json");
        if shared.get(&entry_name).await.is_some() {
            return;
        }
        for piece in kept.files.values() {
            if let Piece::File { hash, .. } = piece {
                let Some(bytes) = self.folder.bytes(Side::Shared, hash) else {
                    return;
                };
                if !shared.put(&format!("files/{hash}"), &bytes).await {
                    return;
                }
            }
        }
        shared.put(&entry_name, &kept.json()).await;
    }

    /// The entry of `result`, from this machine or the bucket, when it fits
    /// `outputs`, and whether it is on this machine. A damaged entry of this
    /// machine is removed, and counts as none.
    async fn find(&self, result: &TaskResult<'_>, outputs: &[String]) -> Option<(Entry, bool)> {
        let side = Side::of(result.machine);
        let name = entry::name(&[result.key]);
        if let Some(bytes) = self.folder.entry_bytes(side, &name) {
            match Entry::read(&bytes, result.key, outputs) {
                Some(found) => return Some((found, true)),
                None => {
                    self.warn(DAMAGED.to_owned());
                    self.folder.forget_entry(side, &name);
                }
            }
        }
        if side == Side::Machine {
            return None;
        }
        let bytes = self
            .shared
            .as_ref()?
            .get(&format!("tasks/{name}.json"))
            .await?;
        let found = Entry::read(&bytes, result.key, outputs);
        if found.is_none() {
            self.warn(DAMAGED.to_owned());
        }
        Some((found?, false))
    }

    /// Whether the cache of this machine holds each file of `hashes`,
    /// checked against its hash, after it fetched the missing ones from the
    /// bucket.
    async fn fetch(&self, side: Side, hashes: &BTreeSet<&str>) -> bool {
        for hash in hashes {
            if self.folder.has(side, hash) {
                continue;
            }
            let shared = match (side, &self.shared) {
                (Side::Shared, Some(shared)) => shared,
                _ => return false,
            };
            let Some(bytes) = shared.get(&format!("files/{hash}")).await else {
                return false;
            };
            if self.folder.keep_bytes(side, hash, &bytes).is_err() {
                return false;
            }
        }
        true
    }

    /// Puts back the outputs of `result`, or says whether it would. Each
    /// file on the disk must be what urepo last put there, or what the
    /// result holds. Anything else blocks the restore, and nothing is
    /// written. A file of the bucket downloads only when the restore writes
    /// it.
    pub(crate) async fn put_back(&self, result: &TaskResult<'_>, write: bool) -> Restore {
        let blocked = |path: &str| Restore::Blocked {
            path: path.to_owned(),
        };
        let outputs = match self.outputs(result) {
            Ok(outputs) => outputs,
            Err(output) => {
                let side = Side::of(result.machine);
                let name = entry::name(&[result.key]);
                return if self.folder.entry_bytes(side, &name).is_some() {
                    blocked(&output)
                } else {
                    Restore::Missing
                };
            }
        };
        let Some((found, local)) = self.find(result, &outputs).await else {
            return Restore::Missing;
        };
        let walked = match walk(self.sys, &self.root, result.project, &outputs) {
            Ok(walked) => walked,
            Err(Stopped { path }) => return blocked(&path),
        };
        let mut record = self.record(result.task);
        if let Some((path, _)) = walked
            .files
            .iter()
            .find(|(path, piece)| !record.holds(path, piece))
        {
            return blocked(path);
        }
        if !write {
            return Restore::Done;
        }
        let side = Side::of(result.machine);
        let name = entry::name(&[result.key]);
        let missing: BTreeSet<&str> = found
            .files
            .iter()
            .filter(|(path, piece)| walked.files.get(*path) != Some(*piece))
            .filter_map(|(_, piece)| match piece {
                Piece::File { hash, .. } => Some(hash.as_str()),
                Piece::Link { .. } => None,
            })
            .collect();
        if !self.fetch(side, &missing).await {
            if local {
                self.folder.forget_entry(side, &name);
            }
            return Restore::Missing;
        }
        if local {
            if trim::age(self.sys, &self.folder.entry_path(side, &name))
                .is_some_and(|age| age >= DAY)
            {
                let _used = self.folder.write_entry(side, &name, &found);
            }
        } else if self.folder.open().is_err()
            || self.folder.write_entry(side, &name, &found).is_err()
        {
            return Restore::Missing;
        }
        for (path, piece) in &found.files {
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
        if let Some(path) = self.write(result, &outputs, side, &found, &walked) {
            return blocked(&path);
        }
        // A record that cannot be written keeps both pieces of each path, and each is urepo's.
        let _recorded = self.set_record(result.task, &Record::of(result.task, &found.files));
        Restore::Done
    }

    /// Makes the outputs on the disk, as `walked` found them, what `found`
    /// holds: it removes each file that `found` does not have, then each
    /// folder that held one and is now empty, then puts each file that
    /// differs, and gives each folder that it made its permission bits. Just before it removes or replaces a file, it checks that
    /// the file is still what the walk found, and it puts a file where the
    /// walk found nothing only when nothing is there yet. So a file that a
    /// person writes after the walk is never lost. It returns the first
    /// path that it could not write.
    fn write(
        &self,
        result: &TaskResult<'_>,
        outputs: &[String],
        side: Side,
        found: &Entry,
        walked: &Walked,
    ) -> Option<String> {
        let at = |path: &str| PathBuf::from(join(result.project, path));
        let mut emptied = BTreeSet::new();
        for path in walked.files.keys() {
            if found.files.contains_key(path) {
                continue;
            }
            if !self.unchanged(result, path, walked)
                || self.sys.remove_below(&self.root, &at(path)).is_err()
            {
                return Some(path.clone());
            }
            emptied.insert(path.as_str());
        }
        for folder in walked.folders.keys().rev() {
            let inside = |path: &&str| path.starts_with(&format!("{folder}/"));
            let output = outputs.iter().any(|output| output == folder);
            let needed = found
                .files
                .keys()
                .map(String::as_str)
                .any(|path| inside(&path));
            if !output && !needed && emptied.iter().any(inside) {
                // A folder that still holds a file of another is left as it is.
                let _removed = self.sys.remove_below(&self.root, &at(folder));
            }
        }
        for (path, piece) in &found.files {
            if walked.files.get(path) == Some(piece) {
                continue;
            }
            let file;
            let put = match piece {
                Piece::File { hash, mode } => {
                    file = self.folder.file_path(side, hash);
                    Put::File {
                        from: &file,
                        mode: *mode,
                    }
                }
                Piece::Link { target } => Put::Link {
                    target: Path::new(target),
                },
            };
            let put = if walked.files.contains_key(path) {
                if !self.unchanged(result, path, walked) {
                    return Some(path.clone());
                }
                self.sys.put_below(&self.root, &at(path), put)
            } else {
                self.sys.create_below(&self.root, &at(path), put)
            };
            if put.is_err() {
                return Some(path.clone());
            }
        }
        // A folder that the restore made gets the permission bits that it had, the deepest first.
        for (folder, mode) in found.folders.iter().rev() {
            if walked.folders.contains_key(folder) {
                continue;
            }
            let made = matches!(
                self.sys.look_below(&self.root, &at(folder)),
                Ok(Some(Found::Folder { .. }))
            );
            if made
                && self
                    .sys
                    .set_folder_mode_below(&self.root, &at(folder), *mode)
                    .is_err()
            {
                return Some(folder.clone());
            }
        }
        None
    }

    /// Whether the file at `path` of the outputs is still what `walked`
    /// found there.
    fn unchanged(&self, result: &TaskResult<'_>, path: &str, walked: &Walked) -> bool {
        walk::piece(self.sys, &self.root, result.project, path)
            .is_ok_and(|now| now.as_ref() == walked.files.get(path))
    }

    fn last_path(&self, task: &TaskName) -> PathBuf {
        let name = entry::name(&[&self.root.to_string_lossy(), &task.project, &task.task]);
        Path::new("last").join(format!("{name}.json"))
    }

    fn install_path(&self, workspace: &str) -> PathBuf {
        let name = entry::name(&[&self.root.to_string_lossy(), workspace]);
        Path::new("machine/installs").join(name)
    }

    /// Writes the small file `path` of the cache, and warns one time when
    /// the cache cannot be written.
    fn write_small(&self, path: &Path, bytes: &[u8]) {
        if let Err(error) = self
            .folder
            .open()
            .and_then(|()| self.folder.write(path, bytes))
        {
            self.warn(disk_warning(&error));
        }
    }
}

/// The warning of a cache of this machine that cannot be written.
fn disk_warning(error: &urepo_sys::Error) -> String {
    format!(
        "urepo cannot write its cache on this machine, so it keeps no result: {error}\n  fix: give urepo a home folder that it can write, with room for the outputs of tasks"
    )
}

impl Results for Cache<'_> {
    fn restore<'a>(&'a self, result: &'a TaskResult<'a>, write: bool) -> BoxFuture<'a, Restore> {
        Box::pin(self.put_back(result, write))
    }

    fn list<'a>(&'a self, result: &'a TaskResult<'a>) -> BoxFuture<'a, Option<Listing>> {
        Box::pin(async move { self.listing(result) })
    }

    fn claim<'a>(&'a self, result: &'a TaskResult<'a>, before: &'a Listing) -> BoxFuture<'a, ()> {
        // A record that cannot be written leaves the files of the run unclaimed, so they block a restore.
        Box::pin(async move {
            if let Err(Unkept::Disk(error)) = self.record_run(result, before) {
                self.warn(disk_warning(&error));
            }
        })
    }

    fn save<'a>(&'a self, result: &'a TaskResult<'a>, before: &'a Listing) -> BoxFuture<'a, ()> {
        // A cache that cannot be written never fails a run.
        Box::pin(async move {
            match self.keep(result, before).await {
                Err(Unkept::Disk(error)) => self.warn(disk_warning(&error)),
                Err(Unkept::Unfit(path)) => self.warn(format!(
                    "urepo keeps no result of {}: {path} is a file that urepo cannot put back on every disk, so the task runs each time\n  fix: give each file of its outputs a name that no other differs from only in case, with no control character, and a link that stays in its output",
                    result.task
                )),
                Err(Unkept::Outputs) | Ok(()) => {}
            }
        })
    }

    fn last<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Option<Value>> {
        Box::pin(async move {
            let bytes = self.folder.read(&self.last_path(task))?;
            serde_json::from_slice(&bytes).ok()
        })
    }

    fn set_last<'a>(&'a self, task: &'a TaskName, inputs: &'a Value) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            let json = serde_json::to_vec(inputs).expect("a JSON value is JSON");
            self.write_small(&self.last_path(task), &json);
        })
    }

    fn installed<'a>(&'a self, workspace: &'a str) -> BoxFuture<'a, Option<String>> {
        Box::pin(async move {
            let bytes = self.folder.read(&self.install_path(workspace))?;
            String::from_utf8(bytes).ok()
        })
    }

    fn set_installed<'a>(&'a self, workspace: &'a str, key: &'a str) -> BoxFuture<'a, ()> {
        Box::pin(async move {
            self.write_small(&self.install_path(workspace), key.as_bytes());
        })
    }

    fn warnings(&self) -> Vec<String> {
        let mut warnings = self
            .warnings
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone();
        warnings.extend(self.shared.as_ref().and_then(Shared::warning));
        warnings
    }
}
