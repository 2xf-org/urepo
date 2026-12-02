//! The local store: records as Listing 14, failures, restoring, archives,
//! and cleaning (§4.5, §5).

use std::path::Path;
use std::time::Duration;

use crate::support::store::{self, STORE, blob_path, finished, key, record_path, task};
use urepo_core::git::{GitError, Tracked};
use urepo_core::model::{DryRun, Hash, Size};
use urepo_core::store::{
    Archive, ArchivedFile, Blob, CleanScope, DroppedKind, LocalStore, StoreError,
};
use urepo_core::{ExitStatus, Fault};
use urepo_sys::Sys;
use urepo_sys::sim::{Behaviour, World};

const PROJECT: &str = "/work/hub/api";

/// A limit no test store reaches.
const LARGE: Size = Size::from_bytes(1 << 40);

fn store(sys: &dyn Sys) -> LocalStore<'_> {
    LocalStore::open(sys).expect("the fault-free world allows it")
}

/// A world whose project has built `dist/app` (executable) and `dist/app.map`.
fn built() -> World {
    let mut world = World::new(0);
    world.files_mut().write("/work/hub/api/dist/app", "binary");
    world
        .files_mut()
        .set_executable("/work/hub/api/dist/app", true);
    world.files_mut().write("/work/hub/api/dist/app.map", "map");
    world
        .files_mut()
        .write("/work/hub/api/src/main.rs", "fn main() {}");
    world
}

fn outputs(sys: &dyn Sys) -> Archive {
    Archive::pack(
        sys,
        Path::new(PROJECT),
        &["dist".to_owned()],
        &Tracked::default(),
    )
    .expect("the fault-free world allows it")
}

#[test]
fn a_record_is_written_as_listing_14() {
    let mut world = built();
    let address = task();
    let record = world
        .run(async |sys| {
            let run = finished(key(1), &address, b"ok\n");
            store(sys)
                .record_success(&run, &outputs(sys))
                .await
                .unwrap()
        })
        .finished()
        .unwrap();
    let written = world.files().read(record_path(&key(1))).unwrap().to_vec();
    let expected = format!(
        concat!(
            r#"{{"v":1,"key":"{}","task":"hub/api:test","outputs":"{}","log":"{}","#,
            r#""seconds":112.4,"urepo":"{}","runner":"linux-8cpu","finished":"2026-12-01T14:02:11Z"}}"#,
        ),
        key(1),
        record.outputs,
        record.log,
        env!("CARGO_PKG_VERSION"),
    );
    assert_eq!(String::from_utf8(written).unwrap(), expected);
    store::assert_invariants(world.files());
}

#[test]
fn a_success_is_found_by_its_key() {
    let mut world = built();
    let address = task();
    let (record, found) = world
        .run(async |sys| {
            let store = store(sys);
            assert_eq!(store.lookup(&key(1)).await.unwrap(), None);
            let run = finished(key(1), &address, b"ok\n");
            let record = store.record_success(&run, &outputs(sys)).await.unwrap();
            (record, store.lookup(&key(1)).await.unwrap())
        })
        .finished()
        .unwrap();
    assert_eq!(Some(record), found);
}

#[test]
fn a_failure_never_satisfies_a_lookup_and_keeps_its_output() {
    let mut world = built();
    let address = task();
    world.run(async |sys| {
        let store = store(sys);
        let run = finished(key(1), &address, b"assertion failed\n");
        let failure = store.record_failure(&run, Some(1)).await.unwrap();
        assert_eq!(store.lookup(&key(1)).await.unwrap(), None);
        assert_eq!(store.failure(&key(1)).await.unwrap(), Some(failure.clone()));
        assert_eq!(
            store.log(&failure.log).await.unwrap().as_deref(),
            Some(&b"assertion failed\n"[..])
        );
    });
    store::assert_invariants(world.files());
}

#[test]
fn a_success_removes_the_failure_of_its_key() {
    let mut world = built();
    let address = task();
    let failure = world
        .run(async |sys| {
            let store = store(sys);
            store
                .record_failure(&finished(key(1), &address, b"no"), Some(1))
                .await
                .unwrap();
            let run = finished(key(1), &address, b"yes");
            store.record_success(&run, &outputs(sys)).await.unwrap();
            store.failure(&key(1)).await.unwrap()
        })
        .finished()
        .unwrap();
    assert_eq!(failure, None);
}

#[test]
fn the_first_record_of_a_key_stays() {
    let mut world = built();
    let address = task();
    let (first, second) = world
        .run(async |sys| {
            let store = store(sys);
            let first = store
                .record_success(&finished(key(1), &address, b"first"), &outputs(sys))
                .await
                .unwrap();
            let second = store
                .record_success(&finished(key(1), &address, b"second"), &outputs(sys))
                .await
                .unwrap();
            (first, second)
        })
        .finished()
        .unwrap();
    assert_eq!(first, second);
}

#[test]
fn a_record_whose_blob_is_missing_is_a_miss_until_a_success_replaces_it() {
    let mut world = built();
    let address = task();
    let record = world
        .run(async |sys| {
            let run = finished(key(1), &address, b"ok");
            store(sys)
                .record_success(&run, &outputs(sys))
                .await
                .unwrap()
        })
        .finished()
        .unwrap();
    world.files_mut().remove(blob_path(&record.outputs));
    let (missed, repaired) = world
        .run(async |sys| {
            let store = store(sys);
            let missed = store.lookup(&key(1)).await.unwrap();
            let run = finished(key(1), &address, b"ok");
            store.record_success(&run, &outputs(sys)).await.unwrap();
            (missed, store.lookup(&key(1)).await.unwrap())
        })
        .finished()
        .unwrap();
    assert_eq!(missed, None);
    assert_eq!(repaired, Some(record));
}

#[test]
fn restoring_writes_the_outputs_with_their_executable_bits() {
    let mut world = built();
    let address = task();
    let record = world
        .run(async |sys| {
            let run = finished(key(1), &address, b"ok");
            store(sys)
                .record_success(&run, &outputs(sys))
                .await
                .unwrap()
        })
        .finished()
        .unwrap();
    world.files_mut().remove("/work/hub/api/dist");
    let restored = world
        .run(async |sys| {
            store(sys)
                .restore(&record, Path::new(PROJECT))
                .await
                .unwrap()
        })
        .finished()
        .unwrap();
    assert_eq!(restored.written, ["dist/app", "dist/app.map"]);
    let files = world.files();
    assert_eq!(files.read("/work/hub/api/dist/app"), Some(&b"binary"[..]));
    assert!(files.metadata("/work/hub/api/dist/app").unwrap().executable);
    assert!(
        !files
            .metadata("/work/hub/api/dist/app.map")
            .unwrap()
            .executable
    );
}

#[test]
fn restoring_leaves_an_identical_file_untouched() {
    let mut world = built();
    let address = task();
    let record = world
        .run(async |sys| {
            let run = finished(key(1), &address, b"ok");
            store(sys)
                .record_success(&run, &outputs(sys))
                .await
                .unwrap()
        })
        .finished()
        .unwrap();
    world
        .files_mut()
        .write("/work/hub/api/dist/app.map", "edited");
    let before = world
        .files()
        .metadata("/work/hub/api/dist/app")
        .unwrap()
        .modified;
    world.advance(Duration::from_secs(60));
    let restored = world
        .run(async |sys| {
            store(sys)
                .restore(&record, Path::new(PROJECT))
                .await
                .unwrap()
        })
        .finished()
        .unwrap();
    assert_eq!(restored.untouched, ["dist/app"]);
    assert_eq!(restored.written, ["dist/app.map"]);
    let files = world.files();
    assert_eq!(
        files.metadata("/work/hub/api/dist/app").unwrap().modified,
        before
    );
    assert_eq!(files.read("/work/hub/api/dist/app.map"), Some(&b"map"[..]));
}

/// Guards §5.3: an edit of a restored output cannot reach the store.
#[test]
fn an_edit_after_restoring_does_not_damage_the_store() {
    let mut world = built();
    let address = task();
    let record = world
        .run(async |sys| {
            let run = finished(key(1), &address, b"ok");
            let store = store(sys);
            let record = store.record_success(&run, &outputs(sys)).await.unwrap();
            store
                .restore(&record, Path::new("/work/copy"))
                .await
                .unwrap();
            record
        })
        .finished()
        .unwrap();
    world.files_mut().write("/work/copy/dist/app", "edited");
    world.run(async |sys| {
        store(sys)
            .restore(&record, Path::new("/work/again"))
            .await
            .unwrap()
    });
    assert_eq!(
        world.files().read("/work/again/dist/app"),
        Some(&b"binary"[..])
    );
}

#[test]
fn equal_outputs_give_equal_archives() {
    let mut first = built();
    let mut second = World::new(1);
    second.advance(Duration::from_secs(86_400));
    second
        .files_mut()
        .write("/work/hub/api/dist/app.map", "map");
    second.files_mut().write("/work/hub/api/dist/app", "binary");
    second
        .files_mut()
        .set_executable("/work/hub/api/dist/app", true);
    let one = first.run(async |sys| outputs(sys)).finished().unwrap();
    let two = second.run(async |sys| outputs(sys)).finished().unwrap();
    assert_eq!(one.bytes(), two.bytes());
    assert_eq!(one.hash(), two.hash());
}

#[test]
fn an_archive_reads_back_its_files() {
    let files = vec![
        ArchivedFile {
            path: "b/c.txt".to_owned(),
            executable: false,
            bytes: b"c".to_vec(),
        },
        ArchivedFile {
            path: "a".to_owned(),
            executable: true,
            bytes: b"a".to_vec(),
        },
    ];
    let archive = Archive::from_files(&files);
    let read = Archive::from_bytes(archive.bytes().to_vec())
        .unwrap()
        .files()
        .unwrap();
    assert_eq!(read, [files[1].clone(), files[0].clone()]);
}

#[test]
fn outputs_select_globs_and_folders() {
    let mut world = built();
    world
        .files_mut()
        .write("/work/hub/api/target/a.whl", "wheel");
    world
        .files_mut()
        .write("/work/hub/api/target/deep/b.whl", "wheel");
    world
        .files_mut()
        .write("/work/hub/api/target/deep/c.txt", "text");
    let archive = world
        .run(async |sys| {
            let globs = ["**/*.whl".to_owned(), "dist/app".to_owned()];
            Archive::pack(sys, Path::new(PROJECT), &globs, &Tracked::default()).unwrap()
        })
        .finished()
        .unwrap();
    let paths: Vec<String> = archive
        .files()
        .unwrap()
        .into_iter()
        .map(|file| file.path)
        .collect();
    assert_eq!(paths, ["dist/app", "target/a.whl", "target/deep/b.whl"]);
}

#[test]
fn an_output_that_git_tracks_is_refused() {
    let mut world = built();
    let error = world
        .run(async |sys| {
            let tracked = Tracked::from_paths(["dist/app.map"]);
            Archive::pack(sys, Path::new(PROJECT), &["dist".to_owned()], &tracked).unwrap_err()
        })
        .finished()
        .unwrap();
    assert!(
        matches!(&error, StoreError::TrackedOutput { path, .. } if path == "dist/app.map"),
        "{error}"
    );
}

#[test]
fn git_says_which_files_it_tracks() {
    let mut world = built();
    world.process(|invocation| {
        (invocation.command.program == "git" && invocation.folder() == Path::new(PROJECT))
            .then(|| Behaviour::exit(0).stdout("src/main.rs\0dist/app.map\0"))
    });
    let tracked = world
        .run(async |sys| Tracked::ask_git(sys, Path::new(PROJECT)).await.unwrap())
        .finished()
        .unwrap();
    assert_eq!(
        tracked,
        Tracked::from_paths(["dist/app.map", "src/main.rs"])
    );
}

#[test]
fn a_folder_outside_git_tracks_nothing() {
    let mut world = built();
    world.process(|invocation| {
        (invocation.command.program == "git").then(|| {
            Behaviour::exit(128)
                .stderr("fatal: not a git repository (or any of the parent directories): .git\n")
        })
    });
    let tracked = world
        .run(async |sys| Tracked::ask_git(sys, Path::new(PROJECT)).await.unwrap())
        .finished()
        .unwrap();
    assert_eq!(tracked, Tracked::default());
}

/// A machine without git cannot say what is tracked: the caller must
/// install it, so the error exits 2.
#[test]
fn a_missing_git_says_to_install_it() {
    let mut world = built();
    world.set_variable("PATH", "/nowhere");
    let error = world
        .run(async |sys| Tracked::ask_git(sys, Path::new(PROJECT)).await)
        .finished()
        .unwrap()
        .expect_err("no git");
    assert!(matches!(error, GitError::NotStarted { .. }), "{error}");
    assert!(error.to_string().contains("install git"), "{error}");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
}

/// Records keys 1, 2 and 3 an hour apart, then uses key 1 again.
fn three_records() -> World {
    let mut world = built();
    let address = task();
    for number in 1..=3 {
        world
            .files_mut()
            .write("/work/hub/api/dist/app", format!("binary {number}"));
        world.run(async |sys| {
            let log = format!("run {number}");
            let run = finished(key(number), &address, log.as_bytes());
            store(sys)
                .record_success(&run, &outputs(sys))
                .await
                .expect("the fault-free world allows it");
        });
        world.advance(Duration::from_secs(7200));
    }
    world.run(async |sys| {
        store(sys)
            .lookup(&key(1))
            .await
            .expect("the fault-free world allows it")
            .expect("the fault-free world allows it")
    });
    world.advance(Duration::from_secs(7200));
    world
}

fn store_bytes(world: &mut World) -> u64 {
    world
        .run(async |sys| {
            store(sys)
                .status(Size::from_bytes(0))
                .expect("the fault-free world allows it")
                .local
                .bytes
                .bytes()
        })
        .finished()
        .expect("the run is not killed")
}

#[test]
fn cleaning_drops_the_least_recently_used_first() {
    let mut world = three_records();
    let bytes = store_bytes(&mut world);
    let view = world
        .run(async |sys| {
            let keep = Size::from_bytes(bytes - 1);
            store(sys)
                .clean(keep, CleanScope::DownToKeep, DryRun::Off)
                .unwrap()
        })
        .finished()
        .unwrap();
    let dropped: Vec<_> = view.dropped.iter().map(|entry| entry.key).collect();
    assert_eq!(dropped, [key(2)]);
    assert_eq!(view.dropped[0].kind, DroppedKind::Record);
    assert_eq!(
        view.dropped[0].bytes.bytes(),
        view.bytes_before.bytes() - view.bytes_after.bytes()
    );
    assert!(view.bytes_after.bytes() < bytes);
    assert_eq!(store_bytes(&mut world), view.bytes_after.bytes());
    let found = world
        .run(async |sys| {
            let store = store(sys);
            let mut found = Vec::new();
            for number in 1..=3 {
                found.push(store.lookup(&key(number)).await.unwrap().is_some());
            }
            found
        })
        .finished()
        .unwrap();
    assert_eq!(found, [true, false, true]);
    store::assert_invariants(world.files());
}

#[test]
fn a_dry_run_reports_and_removes_nothing() {
    let mut world = three_records();
    let before = world.files().clone();
    let view = world
        .run(async |sys| {
            store(sys)
                .clean(Size::from_bytes(0), CleanScope::DownToKeep, DryRun::On)
                .unwrap()
        })
        .finished()
        .unwrap();
    assert_eq!(view.dropped.len(), 3);
    assert_eq!(view.bytes_after, Size::from_bytes(0));
    let freed: u64 = view.dropped.iter().map(|entry| entry.bytes.bytes()).sum();
    assert_eq!(freed, view.bytes_before.bytes());
    assert_eq!(world.files(), &before);
}

#[test]
fn cleaning_all_empties_the_store() {
    let mut world = three_records();
    let view = world
        .run(async |sys| {
            store(sys)
                .clean(LARGE, CleanScope::All, DryRun::Off)
                .unwrap()
        })
        .finished()
        .unwrap();
    assert_eq!(view.bytes_after, Size::from_bytes(0));
    let freed: u64 = view.dropped.iter().map(|entry| entry.bytes.bytes()).sum();
    assert_eq!(freed, view.bytes_before.bytes());
    let left: Vec<_> = world
        .files()
        .paths()
        .filter(|path| path.starts_with(Path::new(STORE).join("v1")))
        .collect();
    assert!(left.is_empty(), "{left:?}");
}

#[test]
fn a_young_blob_no_record_names_is_kept_and_an_old_one_removed() {
    let mut world = built();
    let young = blob_path(&Hash::of(b"young"));
    world
        .files_mut()
        .write(blob_path(&Hash::of(b"old")), Blob::new(b"old").stored());
    world.advance(Duration::from_secs(7200));
    world
        .files_mut()
        .write(&young, Blob::new(b"young").stored());
    let view = world
        .run(async |sys| {
            store(sys)
                .clean(LARGE, CleanScope::DownToKeep, DryRun::Off)
                .unwrap()
        })
        .finished()
        .unwrap();
    assert_eq!(view.blobs, 1);
    assert!(world.files().read(&young).is_some());
    assert!(world.files().read(blob_path(&Hash::of(b"old"))).is_none());
}

#[test]
fn status_counts_what_the_store_holds() {
    let mut world = three_records();
    let address = task();
    world.run(async |sys| {
        store(sys)
            .record_failure(&finished(key(4), &address, b"no"), Some(2))
            .await
            .unwrap();
    });
    let view = world
        .run(async |sys| store(sys).status(Size::from_bytes(10)).unwrap())
        .finished()
        .unwrap();
    assert_eq!(view.v, 1);
    assert_eq!(
        (view.local.records, view.local.failures, view.local.keep),
        (3, 1, Size::from_bytes(10))
    );
    assert_eq!(view.local.folder, Path::new(STORE));
    assert!(view.local.blobs >= 4, "{view:?}");
    assert_eq!(view.local.bytes.bytes(), store::bytes(world.files()));
    let json = serde_json::to_value(&view).unwrap();
    assert_eq!(
        json["local"]["keep"], "10B",
        "a size is written as `keep` is"
    );
}
