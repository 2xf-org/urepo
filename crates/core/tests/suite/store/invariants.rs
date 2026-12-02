//! The store's invariants of Table 9, over many seeds with kills and failed
//! writes: a record is readable only when all its blobs are, concurrent
//! writers of one key leave one valid record, cleaning never removes a blob
//! that a readable record names, and a kill at any step leaves a store that
//! the next run reads correctly.
//!
//! `UREPO_SEEDS=1000000 cargo test --release -p urepo-core --test suite store::invariants`
//! runs the acceptance of W4.

use std::path::Path;
use std::time::Duration;

use crate::support::store::{
    self, STORE, blob_is_whole, blob_path, finished, key, record_path, task,
};
use futures::future;
use urepo_core::Error;
use urepo_core::model::{DryRun, Size};
use urepo_core::store::{
    Archive, ArchivedFile, Blob, CleanScope, Disk, LocalStore, ObjectEntry, Objects, Record,
    Records, StoreError,
};
use urepo_sys::sim::{self, Chance, Faults, Kill, World};
use urepo_sys::{BoxFuture, Created, Sys};

const PROJECT: &str = "/work/hub/api";

/// Kills and failed writes, often enough that most seeds see one.
const FAULTS: Faults = Faults {
    kill: Kill::Chance(Chance::one_in(40)),
    write: Chance::one_in(15),
    ..Faults::NONE
};

/// A small number the seed chooses, from `0` to `count - 1`.
fn choose(world: &World, salt: u64, count: u64) -> u64 {
    let mixed = (world.seed() ^ salt.wrapping_mul(0x9e37_79b9_7f4a_7c15))
        .wrapping_mul(0xbf58_476d_1ce4_e5b9);
    (mixed >> 32) % count
}

/// The outputs of run `number`: one or two small files.
fn outputs(number: u64) -> Archive {
    let mut files = vec![ArchivedFile {
        path: "dist/app".to_owned(),
        executable: true,
        bytes: format!("binary {number}").into_bytes(),
    }];
    if number.is_multiple_of(2) {
        files.push(ArchivedFile {
            path: "dist/app.map".to_owned(),
            executable: false,
            bytes: b"map".to_vec(),
        });
    }
    Archive::from_files(&files)
}

/// Records key `number` with outputs and a log that depend on `variant`,
/// as a task that is not repeatable would.
async fn record(sys: &dyn Sys, number: u64, variant: u64) -> Result<Record, Error> {
    let address = task();
    let log = format!("run {number} variant {variant}");
    let run = finished(key(number), &address, log.as_bytes());
    Ok(LocalStore::open(sys)?
        .record_success(&run, &outputs(number + variant))
        .await?)
}

/// After a fault-free run: a lookup finds a record exactly when its file is
/// there with both blobs whole, and restoring it gives its outputs.
fn assert_next_run_reads(world: &mut World, keys: u64) {
    world.set_faults(Faults::NONE);
    let expected: Vec<Option<Record>> = (0..keys)
        .map(|number| {
            let files = world.files();
            files
                .read(record_path(&key(number)))
                .and_then(Record::parse)
                .filter(|record| record.blobs().iter().all(|hash| blob_is_whole(files, hash)))
        })
        .collect();
    let found = world
        .run(async |sys| {
            let store = LocalStore::open(sys).expect("the fault-free world allows it");
            let mut found = Vec::new();
            for number in 0..keys {
                let record = store
                    .lookup(&key(number))
                    .await
                    .expect("the fault-free world allows it");
                if let Some(record) = &record {
                    let folder = format!("/restored/{number}");
                    store
                        .restore(record, Path::new(&folder))
                        .await
                        .expect("the fault-free world allows it");
                }
                found.push(record);
            }
            found
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(found, expected, "a lookup disagrees with the files");
    for (number, record) in found.iter().enumerate() {
        let Some(record) = record else {
            continue;
        };
        let content = world
            .files()
            .read(blob_path(&record.outputs))
            .expect("the fault-free world allows it");
        let archive = Archive::from_bytes(
            Blob::open(&record.outputs, content).expect("the fault-free world allows it"),
        )
        .expect("the fault-free world allows it");
        for file in archive.files().expect("the fault-free world allows it") {
            let restored = Path::new("/restored")
                .join(number.to_string())
                .join(&file.path);
            assert_eq!(world.files().read(&restored), Some(file.bytes.as_slice()));
        }
    }
}

#[test]
fn a_record_is_readable_only_when_all_its_blobs_are() {
    sim::check(|world| {
        world.set_faults(FAULTS);
        let keys = 1 + choose(world, 1, 3);
        world.run(async |sys| {
            for number in 0..keys {
                let _ = record(sys, number, 0).await;
            }
        });
        store::assert_invariants(world.files());
        if choose(world, 2, 2) == 0
            && let Some((_, Some(lost))) = store::records(world.files()).first()
        {
            let blob = lost.blobs()[usize::try_from(choose(world, 3, 2)).unwrap()];
            world.files_mut().remove(blob_path(&blob));
        }
        assert_next_run_reads(world, keys);
    });
}

#[test]
fn a_kill_at_any_step_leaves_a_store_the_next_run_reads() {
    sim::check(|world| {
        world.set_faults(FAULTS);
        for run in 0..3 {
            world.run(async |sys| {
                let _ = record(sys, run % 2, run).await;
                let Ok(store) = LocalStore::open(sys) else {
                    return;
                };
                if let Ok(Some(found)) = store.lookup(&key(0)).await {
                    let _ = store.restore(&found, Path::new(PROJECT)).await;
                }
            });
            store::assert_invariants(world.files());
        }
        assert_next_run_reads(world, 2);
    });
}

/// Objects that wait a time the seed chooses before each call, so that the
/// calls of writers polled together interleave in every order.
struct Interleaving<'a> {
    sys: &'a dyn Sys,
    inner: &'a dyn Objects,
}

impl Interleaving<'_> {
    async fn pause(&self) {
        let millis = self.sys.random() % 4;
        self.sys.sleep(Duration::from_millis(millis)).await;
    }
}

impl Objects for Interleaving<'_> {
    fn get<'call>(
        &'call self,
        name: &'call str,
    ) -> BoxFuture<'call, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            self.pause().await;
            self.inner.get(name).await
        })
    }

    fn put_if_absent<'call>(
        &'call self,
        name: &'call str,
        bytes: &'call [u8],
    ) -> BoxFuture<'call, Result<Created, StoreError>> {
        Box::pin(async move {
            self.pause().await;
            self.inner.put_if_absent(name, bytes).await
        })
    }

    fn list<'call>(
        &'call self,
        prefix: &'call str,
    ) -> BoxFuture<'call, Result<Vec<ObjectEntry>, StoreError>> {
        Box::pin(async move {
            self.pause().await;
            self.inner.list(prefix).await
        })
    }
}

/// The record that writer `variant` of key 0 writes, with its blobs.
fn candidate(variant: u64) -> (Record, Blob, Blob) {
    let address = task();
    let log = format!("variant {variant}");
    let archive = outputs(variant);
    let outputs = Blob::new(archive.bytes());
    let log = Blob::new(log.as_bytes());
    let run = finished(key(0), &address, b"");
    let record = Record {
        v: Record::VERSION,
        key: key(0),
        task: address.clone(),
        outputs: outputs.hash(),
        log: log.hash(),
        seconds: run.duration,
        urepo: "0.1.0".parse().expect("the test writes a valid value"),
        runner: run.runner.to_owned(),
        finished: run.finished,
    };
    (record, outputs, log)
}

#[test]
fn concurrent_writers_of_one_key_leave_one_valid_record() {
    sim::check(|world| {
        world.set_faults(FAULTS);
        let writers = 2 + choose(world, 4, 3);
        let candidates: Vec<_> = (0..writers).map(candidate).collect();
        world.run(async |sys| {
            let disk = Disk::new(sys, STORE.into());
            let objects = Interleaving { sys, inner: &disk };
            let records = Records::new(&objects);
            let puts = candidates.iter().map(|(record, outputs, log)| async move {
                records.put(record, &[outputs, log]).await
            });
            let _ = future::join_all(puts).await;
        });
        store::assert_invariants(world.files());
        let written = store::records(world.files());
        assert!(written.len() <= 1, "one key has one record");
        if let Some((_, Some(record))) = written.first() {
            assert!(
                candidates
                    .iter()
                    .any(|(candidate, _, _)| candidate == record),
                "the record is one a writer wrote whole"
            );
        }
        for run in 0..2 {
            world.set_faults(FAULTS);
            world.run(async |sys| {
                let _ = record(sys, 0, 10 + run).await;
            });
            store::assert_invariants(world.files());
        }
        assert_next_run_reads(world, 1);
    });
}

#[test]
fn cleaning_never_removes_a_blob_that_a_readable_record_names() {
    sim::check(|world| {
        let keys = 2 + choose(world, 5, 3);
        for number in 0..keys {
            world.run(async |sys| {
                let _ = record(sys, number, number % 2).await;
            });
            world.advance(Duration::from_secs(600 * (1 + choose(world, number, 12))));
        }
        let keep = Size::from_bytes(choose(world, 6, 4000));
        let scope = if choose(world, 7, 8) == 0 {
            CleanScope::All
        } else {
            CleanScope::DownToKeep
        };
        world.set_faults(FAULTS);
        world.run(async |sys| {
            if let Ok(store) = LocalStore::open(sys) {
                let _ = store.clean(keep, scope, DryRun::Off);
            }
        });
        store::assert_invariants(world.files());
        world.set_faults(Faults::NONE);
        world.advance(Duration::from_secs(7200));
        world.run(async |sys| {
            let store = LocalStore::open(sys).unwrap();
            store.clean(keep, scope, DryRun::Off).unwrap();
        });
        store::assert_invariants(world.files());
        let bytes = store::bytes(world.files());
        assert!(
            bytes <= keep.bytes(),
            "a clean leaves {bytes} bytes over a limit of {}",
            keep.bytes()
        );
        assert_next_run_reads(world, keys);
    });
}
