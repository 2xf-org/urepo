//! Cleaning the local store, and the view of `urepo store clean`.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use serde::Serialize;
use urepo_sys::Timestamp;

use crate::error::{Error, Exits};
use crate::key::Key;
use crate::model::Hash;
use crate::model::{DryRun, Size, TaskAddress};
use crate::store::local::local_store::LocalStore;
use crate::store::objects::ObjectEntry;
use crate::store::records::failure::Failure;
use crate::store::records::object_name::{self, Parsed};
use crate::store::records::record::Record;
use crate::store::store_error::StoreError;

/// How long a blob that no record names, or a temporary file, is kept, so
/// that cleaning does not take the blobs of a record another process is
/// about to write.
const GRACE: Duration = Duration::from_secs(3600);

/// How much `urepo store clean` drops.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CleanScope {
    /// The least recently used entries, until the store fits in `keep`.
    DownToKeep,
    /// Everything, for `--all`.
    All,
}

/// What `urepo store clean` dropped, or would drop in a dry run.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StoreCleanView {
    /// The version of the view, 1.
    pub v: u32,
    /// Whether anything was removed.
    pub dry_run: DryRun,
    /// How much was asked for.
    pub scope: CleanScope,
    /// The size limit, `keep` of `[store]`.
    pub keep: Size,
    /// The size of the store before.
    pub bytes_before: Size,
    /// The size of the store after.
    pub bytes_after: Size,
    /// The records and failures dropped, least recently used first.
    pub dropped: Vec<DroppedEntry>,
    /// How many blobs were dropped with them, or because no record names
    /// them.
    pub blobs: u64,
}

/// A record or failure that cleaning dropped.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DroppedEntry {
    /// Its key.
    pub key: Key,
    /// Its task.
    pub task: TaskAddress,
    /// Whether it was a success or a failure.
    pub kind: DroppedKind,
    /// The bytes it freed, with the blobs no other entry names.
    pub bytes: Size,
}

/// What an entry of the local store is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DroppedKind {
    /// A record of a success.
    Record,
    /// A failure kept for `urepo task why`.
    Failure,
}

/// A record or a failure, with what it holds on to.
struct Entry {
    name: String,
    key: Key,
    task: TaskAddress,
    kind: DroppedKind,
    blobs: Vec<Hash>,
    /// Its own bytes and its use mark's.
    bytes: u64,
    last_used: Timestamp,
}

/// A file that is not part of a whole entry: an unreadable record or
/// failure, a use mark without a record, a tree without a blob, or a
/// temporary file.
struct Stray {
    name: String,
    bytes: u64,
    stale: Stale,
}

/// Everything under `v1/`, sorted out.
struct Inventory {
    entries: Vec<Entry>,
    blobs: BTreeMap<Hash, ObjectEntry>,
    /// The size of each unpacked tree, by its archive's hash.
    trees: BTreeMap<Hash, u64>,
    /// The use mark of each key.
    marks: BTreeMap<Key, ObjectEntry>,
    strays: Vec<Stray>,
    total: u64,
    /// When the inventory was taken.
    now: Timestamp,
}

/// Whether a file is older than the grace period.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stale {
    Yes,
    No,
}

impl LocalStore<'_> {
    /// Drops entries of the local store: with [`CleanScope::DownToKeep`],
    /// the least recently used records and failures until the store fits in
    /// `keep`; with [`CleanScope::All`], everything.
    ///
    /// A record is removed before its blobs, and a blob is removed only when
    /// no remaining record or failure names it, so cleaning never takes a
    /// blob that a readable record names. A blob that no record names, and a
    /// temporary file, is removed once it is an hour old.
    ///
    /// # Errors
    ///
    /// When the store cannot be listed or a removal fails. What was removed
    /// before stays removed, and the store stays readable.
    pub fn clean(
        &self,
        keep: Size,
        scope: CleanScope,
        dry_run: DryRun,
    ) -> Result<StoreCleanView, Error> {
        let mut inventory = self.inventory()?;
        let bytes_before = inventory.total;
        let mut references: BTreeMap<Hash, usize> = BTreeMap::new();
        for entry in &inventory.entries {
            for blob in &entry.blobs {
                *references.entry(*blob).or_default() += 1;
            }
        }
        let blob_bytes = |inventory: &Inventory, hash: &Hash| {
            inventory.blobs.get(hash).map_or(0, |blob| blob.size)
                + inventory.trees.get(hash).copied().unwrap_or(0)
        };
        let mut total = inventory.total;
        let mut doomed: Vec<Hash> = Vec::new();
        for (hash, blob) in &inventory.blobs {
            let orphan = !references.contains_key(hash);
            if orphan
                && (scope == CleanScope::All || stale(blob.modified, inventory.now) == Stale::Yes)
            {
                total -= blob_bytes(&inventory, hash);
                doomed.push(*hash);
            }
        }
        for stray in &inventory.strays {
            if scope == CleanScope::All || stray.stale == Stale::Yes {
                total -= stray.bytes;
            }
        }
        inventory.entries.sort_by_key(|entry| entry.last_used);
        let mut dropped: Vec<(&Entry, u64)> = Vec::new();
        for entry in &inventory.entries {
            if scope == CleanScope::DownToKeep && total <= keep.bytes() {
                break;
            }
            let mut freed = entry.bytes;
            for blob in &entry.blobs {
                let Some(count) = references.get_mut(blob) else {
                    continue;
                };
                *count -= 1;
                if *count == 0 && inventory.blobs.contains_key(blob) {
                    freed += blob_bytes(&inventory, blob);
                    doomed.push(*blob);
                }
            }
            total -= freed;
            dropped.push((entry, freed));
        }
        if dry_run == DryRun::Off {
            let entries: Vec<&Entry> = dropped.iter().map(|(entry, _)| *entry).collect();
            self.remove(&inventory, &entries, &doomed, scope)?;
        }
        Ok(StoreCleanView {
            v: 1,
            dry_run,
            scope,
            keep,
            bytes_before: Size::from_bytes(bytes_before),
            bytes_after: Size::from_bytes(if scope == CleanScope::All { 0 } else { total }),
            dropped: dropped
                .iter()
                .map(|(entry, freed)| DroppedEntry {
                    key: entry.key,
                    task: entry.task.clone(),
                    kind: entry.kind,
                    bytes: Size::from_bytes(*freed),
                })
                .collect(),
            blobs: doomed.len() as u64,
        })
    }

    /// Removes the dropped entries first and their blobs after, so that a
    /// kill between leaves blobs no record names, never the reverse.
    fn remove(
        &self,
        inventory: &Inventory,
        dropped: &[&Entry],
        blobs: &[Hash],
        scope: CleanScope,
    ) -> Result<(), StoreError> {
        let disk = self.disk();
        for entry in dropped {
            disk.remove(&entry.name)?;
            if let Some(mark) = inventory.marks.get(&entry.key) {
                disk.remove(&mark.name)?;
            }
        }
        for stray in &inventory.strays {
            if scope == CleanScope::All || stray.stale == Stale::Yes {
                disk.remove(&stray.name)?;
            }
        }
        for blob in blobs {
            disk.remove(&object_name::tree(blob))?;
            disk.remove(&object_name::blob(blob))?;
        }
        if scope == CleanScope::All {
            disk.remove(object_name::VERSION)?;
        }
        Ok(())
    }

    /// Lists every file under `v1/`, and reads every record and failure.
    fn inventory(&self) -> Result<Inventory, StoreError> {
        let disk = self.disk();
        let now = disk.sys().wall();
        let mut inventory = Inventory {
            entries: Vec::new(),
            blobs: BTreeMap::new(),
            trees: BTreeMap::new(),
            marks: BTreeMap::new(),
            strays: Vec::new(),
            total: 0,
            now,
        };
        let mut entries = Vec::new();
        for file in disk.files(&format!("{}/", object_name::VERSION))? {
            inventory.total += file.size;
            match object_name::parse(&file.name) {
                Parsed::Record(_) => entries.push((file, DroppedKind::Record)),
                Parsed::Failure(_) => entries.push((file, DroppedKind::Failure)),
                Parsed::UseMark(key) => {
                    inventory.marks.insert(key, file);
                }
                Parsed::Blob(hash) => {
                    inventory.blobs.insert(hash, file);
                }
                Parsed::Tree(hash) => *inventory.trees.entry(hash).or_default() += file.size,
                Parsed::Partial => inventory.strays.push(Stray {
                    stale: stale(file.modified, now),
                    name: file.name,
                    bytes: file.size,
                }),
                Parsed::Other => {}
            }
        }
        for (file, kind) in entries {
            let read = disk.sys().read(&disk.path(&file.name)).ok();
            let parsed = read.and_then(|bytes| match kind {
                DroppedKind::Record => Record::parse(&bytes)
                    .map(|record| (record.key, record.blobs().to_vec(), record.task)),
                DroppedKind::Failure => Failure::parse(&bytes)
                    .map(|failure| (failure.key, vec![failure.log], failure.task)),
            });
            let Some((key, blobs, task)) = parsed else {
                inventory.strays.push(Stray {
                    name: file.name,
                    bytes: file.size,
                    stale: Stale::Yes,
                });
                continue;
            };
            let mark = match kind {
                DroppedKind::Record => inventory.marks.get(&key),
                DroppedKind::Failure => None,
            };
            inventory.entries.push(Entry {
                name: file.name,
                key,
                task,
                kind,
                blobs,
                bytes: file.size + mark.map_or(0, |mark| mark.size),
                last_used: mark.map_or(file.modified, |mark| mark.modified.max(file.modified)),
            });
        }
        let recorded: BTreeSet<Key> = inventory
            .entries
            .iter()
            .filter(|entry| entry.kind == DroppedKind::Record)
            .map(|entry| entry.key)
            .collect();
        for (key, mark) in &inventory.marks {
            if !recorded.contains(key) {
                inventory.strays.push(Stray {
                    name: mark.name.clone(),
                    bytes: mark.size,
                    stale: stale(mark.modified, now),
                });
            }
        }
        for (hash, bytes) in &inventory.trees {
            if !inventory.blobs.contains_key(hash) {
                inventory.strays.push(Stray {
                    name: object_name::tree(hash),
                    bytes: *bytes,
                    stale: Stale::Yes,
                });
            }
        }
        Ok(inventory)
    }
}

/// Whether a file modified at `modified` is past the grace period at `now`.
fn stale(modified: Timestamp, now: Timestamp) -> Stale {
    if modified.since_epoch().saturating_add(GRACE) <= now.since_epoch() {
        Stale::Yes
    } else {
        Stale::No
    }
}

impl Exits for StoreCleanView {}
