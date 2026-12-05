//! The tests of the cache: a result comes back whole or not at all, with
//! its bytes and its permission bits, and urepo never writes outside the
//! cache or over a file that it did not write.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

use urepo_api::{Bucket, ExtensionError, Listing, Restore, Results, TaskName, TaskResult};
use urepo_sys::sim::{self, Faults, Kill, World};
use urepo_sys::{BoxFuture, Sys, replace};

use crate::task::cache::Cache;
use crate::task::cache::entry::{self, Entry, Folders, Pieces};

const ROOT: &str = "/repo";
const FOLDER: &str = "/cache";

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

fn cache(sys: &dyn Sys) -> Cache<'_> {
    Cache::new(sys, PathBuf::from(FOLDER), Path::new(ROOT))
}

/// Where the entry of `key` is.
fn entry_path(key: &str, machine: bool) -> PathBuf {
    let side = if machine { "/cache/machine" } else { FOLDER };
    PathBuf::from(format!("{side}/tasks/{}.json", entry::name(&[key])))
}

/// Where the record of `task` is.
fn record_path(task: &TaskName) -> PathBuf {
    let name = entry::name(&[ROOT, &task.project, &task.task]);
    PathBuf::from(format!("/cache/machine/written/{name}.json"))
}

/// The entry of `key` in `world`.
fn kept(world: &mut World, key: &str, machine: bool) -> Option<Entry> {
    let bytes = world.files().read(entry_path(key, machine))?;
    serde_json::from_slice(bytes).ok()
}

/// The JSON of an entry of `key` that holds the files of the JSON `files`,
/// as urepo writes it.
fn held(key: &str, files: &str) -> Vec<u8> {
    let files: Pieces = serde_json::from_str(files).unwrap();
    Entry::new(key, files, Folders::new()).json()
}

/// Runs `c:build` under `key` as urepo does: lists its outputs, lets
/// `task` write, and saves.
async fn ran(cache: &Cache<'_>, result: &TaskResult<'_>, task: impl FnOnce()) {
    let before = cache.list(result).await.unwrap();
    task();
    cache.save(result, &before).await;
}

fn write(sys: &dyn Sys, path: &str, bytes: &[u8]) {
    replace(sys, Path::new(path), bytes).unwrap();
}

#[test]
fn a_saved_result_puts_its_outputs_back_with_their_permission_bits() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    world
        .run(async |sys| {
            let cache = cache(sys);
            let outputs = dist();
            let result = build(&task, "k", &outputs);
            ran(&cache, &result, || {
                write(sys, "/repo/c/dist/index.html", b"<h1>");
                write(sys, "/repo/c/dist/key", b"secret");
            })
            .await;
            sys.remove(Path::new("/repo/c/dist")).unwrap();
        })
        .finished()
        .unwrap();
    let saved = kept(&mut world, "k", false).unwrap();
    let paths: Vec<&String> = saved.files.keys().collect();
    assert_eq!(paths, ["dist/index.html", "dist/key"]);
    assert!(world.files().is_private(FOLDER));
    let restored = world
        .run(async |sys| {
            let outputs = dist();
            cache(sys)
                .restore(&build(&task, "k", &outputs), /* write */ true)
                .await
        })
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Done);
    assert_eq!(
        world.files().read("/repo/c/dist/index.html"),
        Some(&b"<h1>"[..])
    );
    assert_eq!(world.files().read("/repo/c/dist/key"), Some(&b"secret"[..]));
}

#[test]
fn a_file_comes_back_with_the_mode_that_it_had() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let outputs = dist();
    let result = build(&task, "k", &outputs);
    let before = world
        .run(async |sys| cache(sys).list(&result).await.unwrap())
        .finished()
        .unwrap();
    world.files_mut().write("/repo/c/dist/key", "secret");
    world.files_mut().set_mode("/repo/c/dist/key", 0o600);
    world.files_mut().write("/repo/c/dist/run", "#!");
    world.files_mut().set_mode("/repo/c/dist/run", 0o750);
    world
        .run(async |sys| cache(sys).save(&result, &before).await)
        .finished()
        .unwrap();
    world.files_mut().remove("/repo/c/dist");
    let restored = world
        .run(async |sys| cache(sys).restore(&result, /* write */ true).await)
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Done);
    assert_eq!(world.files().mode("/repo/c/dist/key"), Some(0o600));
    assert_eq!(world.files().mode("/repo/c/dist/run"), Some(0o750));
}

#[test]
fn a_restore_replaces_only_what_urepo_put_there_and_removes_the_folders_it_emptied() {
    let mut world = World::new(7);
    world.files_mut().write("/repo/c/index.html", "source");
    let task = TaskName::new("c", "build");
    world
        .run(async |sys| {
            let cache = cache(sys);
            let outputs = dist();
            let first = build(&task, "k1", &outputs);
            ran(&cache, &first, || {
                write(sys, "/repo/c/dist/index.html", b"<h1>")
            })
            .await;
            let second = build(&task, "k2", &outputs);
            ran(&cache, &second, || {
                write(sys, "/repo/c/dist/index.html", b"<h2>");
                write(sys, "/repo/c/dist/sub/old.js", b"made");
            })
            .await;
            assert_eq!(cache.restore(&first, /* write */ true).await, Restore::Done);
            assert_eq!(
                sys.read(Path::new("/repo/c/dist/index.html")).unwrap(),
                b"<h1>"
            );
            assert_eq!(sys.metadata(Path::new("/repo/c/dist/sub")).unwrap(), None);
            write(sys, "/repo/c/dist/mine.txt", b"mine");
            assert_eq!(
                cache.restore(&second, /* write */ true).await,
                Restore::Blocked {
                    path: "dist/mine.txt".to_owned()
                }
            );
            write(sys, "/repo/c/dist/index.html", b"edited");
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
            let cache = cache(sys);
            let outputs = dist();
            let first = build(&task, "k1", &outputs);
            ran(&cache, &first, || write(sys, "/repo/c/dist/made.txt", b"1")).await;
            write(sys, "/repo/c/dist/mine.txt", b"v2");
            let second = build(&task, "k2", &outputs);
            ran(&cache, &second, || {
                write(sys, "/repo/c/dist/made.txt", b"2")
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
    let paths: Vec<String> = kept(&mut world, "k1", false)
        .unwrap()
        .files
        .into_keys()
        .collect();
    assert_eq!(paths, ["dist/made.txt"]);
    assert_eq!(world.files().read("/repo/c/dist/made.txt"), Some(&b"1"[..]));
}

#[test]
fn a_record_that_is_missing_damaged_or_of_another_task_blocks_the_restore() {
    for damage in ["missing", "damaged", "another"] {
        let mut world = World::new(7);
        world.files_mut().create_folder("/repo/c");
        let task = TaskName::new("c", "build");
        world
            .run(async |sys| {
                let cache = cache(sys);
                let outputs = dist();
                let result = build(&task, "k", &outputs);
                ran(&cache, &result, || {
                    write(sys, "/repo/c/dist/made.txt", b"1")
                })
                .await;
                let record = record_path(&task);
                match damage {
                    "missing" => sys.remove(&record).unwrap(),
                    "damaged" => replace(sys, &record, b"{").unwrap(),
                    _ => {
                        let bytes = sys.read(&record).unwrap();
                        let text = String::from_utf8(bytes)
                            .unwrap()
                            .replace("c:build", "d:build");
                        replace(sys, &record, text.as_bytes()).unwrap();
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
fn bytes_in_the_cache_that_are_not_what_their_name_says_are_never_put_back() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    world
        .run(async |sys| {
            let cache = cache(sys);
            let outputs = dist();
            let result = build(&task, "k", &outputs);
            ran(&cache, &result, || {
                write(sys, "/repo/c/dist/a.txt", b"upper");
                write(sys, "/repo/c/dist/b.txt", b"lower");
            })
            .await;
        })
        .finished()
        .unwrap();
    world.files_mut().remove("/repo/c/dist");
    let hashes: Vec<String> = world
        .files()
        .paths()
        .filter(|path| path.starts_with("/cache/files"))
        .filter_map(|path| {
            path.file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .filter(|name| entry::is_hash(name))
        .collect();
    assert_eq!(hashes.len(), 2);
    let swapped = world
        .files()
        .read(format!("/cache/files/{}", hashes[0]))
        .unwrap()
        .to_vec();
    world
        .files_mut()
        .write(format!("/cache/files/{}", hashes[1]), swapped);
    let restored = world
        .run(async |sys| {
            let outputs = dist();
            cache(sys)
                .restore(&build(&task, "k", &outputs), /* write */ true)
                .await
        })
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Missing);
    assert_eq!(world.files().metadata("/repo/c/dist"), None);
    assert!(
        kept(&mut world, "k", false).is_none(),
        "the damaged entry is gone"
    );
}

#[test]
fn an_entry_with_a_path_that_leaves_its_output_or_folds_into_another_is_damaged() {
    let hash = "a".repeat(64);
    for files in [
        r#"{"dist/../../d/user.txt": {"link": {"target": "x"}}}"#.to_owned(),
        r#"{"dist/A.txt": {"link": {"target": "x"}}, "dist/a.txt": {"link": {"target": "y"}}}"#
            .to_owned(),
        r#"{"other/a.txt": {"link": {"target": "x"}}}"#.to_owned(),
        r#"{"dist/l": {"link": {"target": "../../../etc/passwd"}}}"#.to_owned(),
        format!(r#"{{"dist/a": {{"file": {{"hash": "{hash}", "mode": 2541}}}}}}"#),
    ] {
        let mut world = World::new(7);
        world.files_mut().create_folder("/repo/c");
        world
            .files_mut()
            .write(entry_path("k", false), held("k", &files));
        let task = TaskName::new("c", "build");
        let restored = world
            .run(async |sys| {
                let outputs = dist();
                cache(sys)
                    .restore(&build(&task, "k", &outputs), /* write */ true)
                    .await
            })
            .finished()
            .unwrap();
        assert_eq!(restored, Restore::Missing, "{files}");
        assert_eq!(world.files().metadata("/repo/c/dist"), None, "{files}");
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
            let cache = cache(sys);
            for outputs in [vec!["../a".to_owned()], vec![".".to_owned()]] {
                let result = build(&task, "k", &outputs);
                cache.save(&result, &Listing::default()).await;
                assert_eq!(
                    cache.restore(&result, /* write */ true).await,
                    Restore::Missing
                );
            }
            // An entry that exists for the key never writes outside the project.
            let outputs = dist();
            let good = build(&task, "k", &outputs);
            ran(&cache, &good, || write(sys, "/repo/c/dist/app.py", b"made")).await;
            for outputs in [vec!["../a".to_owned()], vec![".".to_owned()]] {
                let result = build(&task, "k", &outputs);
                assert_eq!(
                    cache.restore(&result, /* write */ true).await,
                    Restore::Blocked {
                        path: outputs[0].clone()
                    }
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
fn a_name_that_a_person_wrote_never_makes_a_path_outside_the_cache() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    world.files_mut().write("/victim/settings.json", "mine");
    world
        .files_mut()
        .write("/victim/folder.json/inside.txt", "mine");
    let names = [
        TaskName::new("c", "../../../../victim/settings"),
        TaskName::new("c", "../../../../victim/folder"),
        TaskName::new("../../../victim", "x"),
    ];
    world
        .run(async |sys| {
            let cache = cache(sys);
            for (index, task) in names.iter().enumerate() {
                let key = format!("k{index}");
                let outputs = dist();
                let result = build(task, &key, &outputs);
                sys.remove(Path::new("/repo/c/dist")).unwrap();
                ran(&cache, &result, || {
                    write(sys, "/repo/c/dist/a", key.as_bytes())
                })
                .await;
                cache.set_last(task, &serde_json::json!({})).await;
                cache.set_installed(&task.task, "k").await;
                assert_eq!(
                    cache.restore(&result, /* write */ true).await,
                    Restore::Done
                );
            }
        })
        .finished()
        .unwrap();
    assert_eq!(
        world.files().read("/victim/settings.json"),
        Some(&b"mine"[..])
    );
    assert_eq!(
        world.files().read("/victim/folder.json/inside.txt"),
        Some(&b"mine"[..])
    );
    let outside: Vec<&Path> = world
        .files()
        .paths()
        .filter(|path| {
            !path.starts_with(FOLDER) && !path.starts_with(ROOT) && !path.starts_with("/victim")
        })
        .filter(|path| path.components().count() > 1)
        .collect();
    assert!(outside.is_empty(), "{outside:?}");
}

#[test]
fn two_files_whose_names_fold_into_one_are_never_kept() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "gen");
    let outputs = vec!["gen".to_owned()];
    world
        .run(async |sys| {
            let cache = cache(sys);
            let result = build(&task, "k", &outputs);
            ran(&cache, &result, || {
                write(sys, "/repo/c/gen/A.txt", b"upper");
                write(sys, "/repo/c/gen/a.txt", b"lower");
            })
            .await;
            sys.remove(Path::new("/repo/c/gen")).unwrap();
            assert_eq!(
                cache.restore(&result, /* write */ true).await,
                Restore::Missing
            );
        })
        .finished()
        .unwrap();
}

#[test]
fn a_fifo_in_an_output_is_never_kept_or_opened() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let outputs = dist();
    let result = build(&task, "k", &outputs);
    let before = world
        .run(async |sys| cache(sys).list(&result).await.unwrap())
        .finished()
        .unwrap();
    world.files_mut().write("/repo/c/dist/out.txt", "made");
    world.files_mut().make_fifo("/repo/c/dist/pipe");
    world
        .run(async |sys| cache(sys).save(&result, &before).await)
        .finished()
        .unwrap();
    assert!(kept(&mut world, "k", false).is_none());
}

#[cfg(unix)]
#[test]
fn a_link_whose_target_is_not_unicode_is_never_kept() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt as _;

    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let outputs = dist();
    let result = build(&task, "k", &outputs);
    let before = world
        .run(async |sys| cache(sys).list(&result).await.unwrap())
        .finished()
        .unwrap();
    world.files_mut().link(
        Path::new(OsStr::from_bytes(b"index\xff.html")),
        "/repo/c/dist/l",
    );
    world
        .run(async |sys| cache(sys).save(&result, &before).await)
        .finished()
        .unwrap();
    assert!(kept(&mut world, "k", false).is_none());
}

#[test]
fn a_damaged_entry_counts_as_none_and_is_removed() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    world.files_mut().write(entry_path("k", false), "{");
    let task = TaskName::new("c", "build");
    let restored = world
        .run(async |sys| {
            let outputs = dist();
            cache(sys)
                .restore(&build(&task, "k", &outputs), /* write */ true)
                .await
        })
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Missing);
    assert_eq!(world.files().read(entry_path("k", false)), None);
}

#[test]
fn a_result_of_this_machine_only_lives_apart_and_only_its_owner_reads_it() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/a");
    world
        .run(async |sys| {
            let task = TaskName::new("a", "setup");
            let outputs = dist();
            let result = TaskResult {
                task: &task,
                key: "k",
                machine: true,
                project: "a",
                outputs: &outputs,
            };
            ran(&cache(sys), &result, || {
                write(sys, "/repo/a/dist/token", b"t")
            })
            .await;
        })
        .finished()
        .unwrap();
    assert!(kept(&mut world, "k", true).is_some());
    assert!(kept(&mut world, "k", false).is_none());
    let shared_files = world
        .files()
        .paths()
        .filter(|path| path.parent() == Some(Path::new("/cache/files")))
        .count();
    assert_eq!(
        shared_files, 0,
        "the bytes of a machine result stay in machine/"
    );
    assert!(world.files().is_private(FOLDER));
}

#[test]
fn the_folder_that_the_forge_keeps_restores_the_shared_results_on_another_machine() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let secret = TaskName::new("c", "secret");
    let outputs = dist();
    let shared = build(&task, "k1", &outputs);
    let machine = TaskResult {
        task: &secret,
        key: "k2",
        machine: true,
        ..shared
    };
    world
        .run(async |sys| {
            let cache = cache(sys);
            ran(&cache, &shared, || write(sys, "/repo/c/dist/a", b"1")).await;
            ran(&cache, &machine, || write(sys, "/repo/c/dist/b", b"2")).await;
        })
        .finished()
        .unwrap();
    // A new runner gets the folder without machine/, as the forge keeps it.
    world.files_mut().remove("/cache/machine");
    world.files_mut().remove("/repo/c/dist");
    let restored = world
        .run(async |sys| {
            let cache = cache(sys);
            (
                cache.restore(&shared, /* write */ true).await,
                cache.restore(&machine, /* write */ true).await,
            )
        })
        .finished()
        .unwrap();
    assert_eq!(restored, (Restore::Done, Restore::Missing));
    assert_eq!(world.files().read("/repo/c/dist/a"), Some(&b"1"[..]));
}

#[test]
fn a_cache_that_cannot_be_written_warns_one_time_and_never_fails() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    world.files_mut().write(FOLDER, "a file in the way");
    let task = TaskName::new("c", "build");
    let warnings = world
        .run(async |sys| {
            let cache = cache(sys);
            let outputs = dist();
            for key in ["k1", "k2"] {
                let result = build(&task, key, &outputs);
                ran(&cache, &result, || {
                    write(sys, "/repo/c/dist/a", key.as_bytes())
                })
                .await;
                cache.set_last(&task, &serde_json::json!({})).await;
            }
            cache.warnings()
        })
        .finished()
        .unwrap();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("fix:"), "{warnings:?}");
}

#[test]
fn the_cache_trims_what_no_run_used() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let outputs = dist();
    let old = build(&task, "old", &outputs);
    let used = build(&task, "used", &outputs);
    let new = build(&task, "new", &outputs);
    world
        .run(async |sys| {
            let cache = cache(sys);
            ran(&cache, &old, || write(sys, "/repo/c/dist/a", b"old")).await;
            ran(&cache, &used, || write(sys, "/repo/c/dist/a", b"used")).await;
        })
        .finished()
        .unwrap();
    world
        .files_mut()
        .write("/cache/builds/old-build/app", "app");
    world.files_mut().write("/cache/last/old.json", "{}");
    for _ in 0..10 {
        world.advance(Duration::from_secs(2 * 24 * 60 * 60));
        world
            .run(async |sys| cache(sys).restore(&used, /* write */ true).await)
            .finished()
            .unwrap();
    }
    world
        .run(async |sys| {
            let cache = cache(sys);
            ran(&cache, &new, || write(sys, "/repo/c/dist/a", b"new")).await;
        })
        .finished()
        .unwrap();
    assert!(
        kept(&mut world, "old", false).is_none(),
        "an entry no run used is gone"
    );
    assert!(
        kept(&mut world, "used", false).is_some(),
        "an entry that runs use stays"
    );
    assert!(kept(&mut world, "new", false).is_some());
    let files: Vec<&Path> = world
        .files()
        .paths()
        .filter(|path| path.parent() == Some(Path::new("/cache/files")))
        .collect();
    assert_eq!(
        files.len(),
        2,
        "the bytes of the old entry are gone: {files:?}"
    );
    assert_eq!(world.files().metadata("/cache/builds/old-build"), None);
    assert_eq!(world.files().metadata("/cache/last/old.json"), None);
    assert!(
        world
            .files()
            .paths()
            .any(|path| path.starts_with("/cache/machine/written")),
        "the record of a task that runs stays"
    );
}

/// A bucket in memory that counts its calls, and can stop answering.
#[derive(Default)]
struct Memory {
    files: Mutex<BTreeMap<String, Vec<u8>>>,
    gets: Mutex<Vec<String>>,
    silent: bool,
}

impl Memory {
    fn gets(&self) -> Vec<String> {
        self.gets.lock().unwrap().clone()
    }
}

impl Bucket for &Memory {
    fn get<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Option<Vec<u8>>, ExtensionError>> {
        Box::pin(async move {
            self.gets.lock().unwrap().push(name.to_owned());
            if self.silent {
                return Err(ExtensionError::new("no answer\n  fix: none"));
            }
            Ok(self.files.lock().unwrap().get(name).cloned())
        })
    }

    fn put<'a>(
        &'a self,
        name: &'a str,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            if self.silent {
                return Err(ExtensionError::new("no answer\n  fix: none"));
            }
            self.files
                .lock()
                .unwrap()
                .insert(name.to_owned(), bytes.to_vec());
            Ok(())
        })
    }
}

fn shared<'a>(sys: &'a dyn Sys, bucket: &'a Memory, writes: bool) -> Cache<'a> {
    cache(sys).with_bucket(Box::new(bucket), "s3://acme-cache".to_owned(), writes)
}

#[test]
fn only_a_run_that_writes_the_bucket_puts_a_result_in_it() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let bucket = Memory::default();
    world
        .run(async |sys| {
            let outputs = dist();
            let laptop = build(&task, "k1", &outputs);
            ran(&shared(sys, &bucket, false), &laptop, || {
                write(sys, "/repo/c/dist/a", b"1")
            })
            .await;
            assert!(
                bucket.files.lock().unwrap().is_empty(),
                "a laptop writes nothing"
            );
            let main = build(&task, "k2", &outputs);
            ran(&shared(sys, &bucket, true), &main, || {
                write(sys, "/repo/c/dist/a", b"2")
            })
            .await;
        })
        .finished()
        .unwrap();
    let names: Vec<String> = bucket.files.lock().unwrap().keys().cloned().collect();
    assert_eq!(
        names,
        [
            format!("files/{}", crate::hash::bytes(b"2")),
            format!("tasks/{}.json", entry::name(&["k2"])),
        ]
    );
}

#[test]
fn a_file_downloads_only_when_a_restore_writes_it() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let test = TaskName::new("c", "test");
    let bucket = Memory::default();
    let outputs = dist();
    let built = build(&task, "k1", &outputs);
    let tested = TaskResult {
        task: &test,
        key: "k2",
        outputs: &[],
        ..built
    };
    world
        .run(async |sys| {
            let cache = shared(sys, &bucket, true);
            ran(&cache, &built, || write(sys, "/repo/c/dist/a", b"1")).await;
            ran(&cache, &tested, || {}).await;
        })
        .finished()
        .unwrap();
    // A laptop with an empty cache, and the output already as the result has it.
    world.files_mut().remove(FOLDER);
    let file = format!("files/{}", crate::hash::bytes(b"1"));
    let restored = world
        .run(async |sys| {
            let cache = shared(sys, &bucket, false);
            (
                cache.restore(&built, /* write */ false).await,
                cache.restore(&tested, /* write */ true).await,
                cache.restore(&built, /* write */ true).await,
            )
        })
        .finished()
        .unwrap();
    assert_eq!(
        restored,
        (
            Restore::Blocked {
                path: "dist/a".to_owned()
            },
            Restore::Done,
            Restore::Blocked {
                path: "dist/a".to_owned()
            }
        )
    );
    assert!(!bucket.gets().contains(&file), "{:?}", bucket.gets());
    world.files_mut().remove("/repo/c/dist");
    bucket.gets.lock().unwrap().clear();
    let restored = world
        .run(async |sys| {
            let cache = shared(sys, &bucket, false);
            let dry = cache.restore(&built, /* write */ false).await;
            let gets = bucket.gets();
            (dry, gets, cache.restore(&built, /* write */ true).await)
        })
        .finished()
        .unwrap();
    assert_eq!(restored.0, Restore::Done);
    assert!(!restored.1.contains(&file), "a dry run downloads no file");
    assert_eq!(restored.2, Restore::Done);
    assert!(bucket.gets().contains(&file));
    assert_eq!(world.files().read("/repo/c/dist/a"), Some(&b"1"[..]));
}

/// A new clone at the path of an old one starts with no record: a file in
/// its outputs blocks the restore, even with the content that urepo once
/// put there in the old clone.
#[test]
fn a_new_clone_at_the_path_of_an_old_one_starts_with_no_record() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/.git");
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let outputs = dist();
    let one = build(&task, "k1", &outputs);
    let zero = build(&task, "k0", &outputs);
    let restore = |world: &mut World| {
        world
            .run(async |sys| {
                let cache = cache(sys);
                ran(&cache, &one, || write(sys, "/repo/c/dist/a", b"1")).await;
                ran(&cache, &zero, || write(sys, "/repo/c/dist/a", b"0")).await;
                cache.restore(&one, /* write */ true).await
            })
            .finished()
            .unwrap()
    };
    assert_eq!(restore(&mut world), Restore::Done);
    assert_eq!(world.files().read("/repo/c/dist/a"), Some(&b"1"[..]));
    let name = world
        .files()
        .read("/repo/.git/urepo-clone")
        .map(<[u8]>::to_vec);
    assert!(name.is_some(), "the clone has a name");
    world.files_mut().remove("/repo");
    world.files_mut().create_folder("/repo/.git");
    world.files_mut().write("/repo/c/dist/a", b"1".to_vec());
    let restored = world
        .run(async |sys| cache(sys).restore(&zero, /* write */ true).await)
        .finished()
        .unwrap();
    assert_eq!(
        restored,
        Restore::Blocked {
            path: "dist/a".to_owned()
        }
    );
    assert_eq!(world.files().read("/repo/c/dist/a"), Some(&b"1"[..]));
    assert_ne!(
        world
            .files()
            .read("/repo/.git/urepo-clone")
            .map(<[u8]>::to_vec),
        name,
        "the new clone has its own name"
    );
}

/// A bucket that, while it answers for a file, lets a person write
/// `bytes` at `path`: the moment between the walk of a restore and its
/// write.
struct Racing<'a> {
    inner: &'a Memory,
    sys: &'a dyn Sys,
    path: &'a str,
    bytes: &'a [u8],
}

impl Bucket for Racing<'_> {
    fn get<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Option<Vec<u8>>, ExtensionError>> {
        if name.starts_with("files/") {
            write(self.sys, self.path, self.bytes);
        }
        (&self.inner).get(name)
    }

    fn put<'a>(
        &'a self,
        name: &'a str,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        (&self.inner).put(name, bytes)
    }
}

/// A person writes a file of an output after a restore walked the output
/// and before it writes: the restore stops, and the file of the person
/// stays, both where the walk found nothing and where it found a file of
/// urepo.
#[test]
fn a_file_that_a_person_writes_while_a_restore_runs_is_never_lost() {
    for (path, written) in [
        ("/repo/c/dist/new", "dist/new"),
        ("/repo/c/dist/b", "dist/b"),
    ] {
        let mut world = World::new(7);
        world.files_mut().create_folder("/repo/c");
        let task = TaskName::new("c", "build");
        let bucket = Memory::default();
        let outputs = dist();
        let one = build(&task, "k1", &outputs);
        let zero = build(&task, "k0", &outputs);
        world
            .run(async |sys| {
                let cache = shared(sys, &bucket, true);
                ran(&cache, &one, || {
                    write(sys, "/repo/c/dist/b", b"1");
                    write(sys, "/repo/c/dist/new", b"1");
                })
                .await;
                ran(&cache, &zero, || {
                    write(sys, "/repo/c/dist/b", b"0");
                    sys.remove_below(Path::new("/repo"), Path::new("c/dist/new"))
                        .unwrap();
                })
                .await;
            })
            .finished()
            .unwrap();
        // Only the bucket holds the files of k1 now; the record stays.
        world.files_mut().remove("/cache/tasks");
        world.files_mut().remove("/cache/files");
        let restored = world
            .run(async |sys| {
                let racing = Racing {
                    inner: &bucket,
                    sys,
                    path,
                    bytes: b"person",
                };
                let cache =
                    cache(sys).with_bucket(Box::new(racing), "s3://acme-cache".to_owned(), false);
                cache.restore(&one, /* write */ true).await
            })
            .finished()
            .unwrap();
        assert_eq!(
            restored,
            Restore::Blocked {
                path: written.to_owned()
            },
            "{path}"
        );
        assert_eq!(world.files().read(path), Some(&b"person"[..]), "{path}");
    }
}

#[test]
fn a_bucket_that_does_not_answer_gives_one_warning_and_is_asked_no_more() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let bucket = Memory {
        silent: true,
        ..Memory::default()
    };
    let (restored, warnings) = world
        .run(async |sys| {
            let cache = shared(sys, &bucket, true);
            let outputs = dist();
            let mut restored = Vec::new();
            for task in ["a", "b", "c"] {
                let task = TaskName::new("c", task);
                let result = build(&task, task.task.as_str(), &outputs);
                restored.push(cache.restore(&result, /* write */ true).await);
                ran(&cache, &result, || {
                    write(sys, "/repo/c/dist/x", task.task.as_bytes())
                })
                .await;
            }
            (restored, cache.warnings())
        })
        .finished()
        .unwrap();
    assert_eq!(
        restored,
        [Restore::Missing, Restore::Missing, Restore::Missing]
    );
    assert_eq!(
        warnings,
        ["s3://acme-cache does not answer, so urepo uses only the cache of this machine"]
    );
    assert_eq!(bucket.gets().len(), 1, "{:?}", bucket.gets());
}

#[test]
fn a_damaged_result_in_the_bucket_counts_as_not_there() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let bucket = Memory::default();
    let outputs = dist();
    let result = build(&task, "k", &outputs);
    world
        .run(async |sys| {
            ran(&shared(sys, &bucket, true), &result, || {
                write(sys, "/repo/c/dist/a", b"1")
            })
            .await;
        })
        .finished()
        .unwrap();
    let file = format!("files/{}", crate::hash::bytes(b"1"));
    bucket.files.lock().unwrap().insert(file, b"other".to_vec());
    world.files_mut().remove(FOLDER);
    world.files_mut().remove("/repo/c/dist");
    let restored = world
        .run(async |sys| {
            shared(sys, &bucket, false)
                .restore(&result, /* write */ true)
                .await
        })
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Missing);
    assert_eq!(world.files().metadata("/repo/c/dist/a"), None);
}

#[test]
fn an_install_is_kept_by_workspace() {
    let mut world = World::new(7);
    world
        .run(async |sys| {
            let cache = cache(sys);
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
            let cache = cache(sys);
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

/// One random way to damage the folder of the cache.
fn damage(world: &mut World, pick: u64) {
    let files = world.files();
    let paths: Vec<PathBuf> = files
        .paths()
        .filter(|path| path.starts_with(FOLDER) && files.read(path).is_some())
        .map(Path::to_path_buf)
        .collect();
    if paths.is_empty() {
        return;
    }
    let len = u64::try_from(paths.len()).unwrap();
    let path = &paths[usize::try_from(pick % len).unwrap()];
    let other = &paths[usize::try_from((pick / 7) % len).unwrap()];
    let bytes = world.files().read(path).unwrap().to_vec();
    let files = world.files_mut();
    match (pick / 3) % 5 {
        0 => files.remove(path),
        1 => files.write(path, bytes[..bytes.len() / 2].to_vec()),
        2 => {
            let swapped = world.files().read(other).unwrap().to_vec();
            world.files_mut().write(path, swapped);
        }
        3 => {
            files.remove(path);
            files.link(other, path);
        }
        _ => {
            files.remove(path);
            files.create_folder(path.join("x"));
        }
    }
}

/// The property of the cache: for random results, random damage to the
/// folder of the cache, and random kills, a restore puts back exactly the
/// saved bytes and permission bits, or writes nothing, and the task runs.
#[test]
fn a_restore_gives_the_saved_bytes_and_modes_or_does_nothing() {
    use std::sync::atomic::{AtomicUsize, Ordering};

    let whole = AtomicUsize::new(0);
    let nothing = AtomicUsize::new(0);
    sim::check(|world| {
        let seed = world.seed();
        let count = 1 + seed % 4;
        let mut saved = BTreeMap::new();
        for index in 0..count {
            let path = format!("/repo/c/dist/f{}", (seed >> index) % 3);
            let bytes = format!("{seed}-{index}").into_bytes();
            let mode = [0o600, 0o644, 0o755][usize::try_from((seed >> (index + 2)) % 3).unwrap()];
            saved.insert(path, (bytes, mode));
        }
        world.files_mut().create_folder("/repo/c");
        let task = TaskName::new("c", "build");
        let outputs = dist();
        let result = build(&task, "k", &outputs);
        let before = world
            .run(async |sys| cache(sys).list(&result).await.unwrap())
            .finished()
            .unwrap();
        for (path, (bytes, mode)) in &saved {
            world.files_mut().write(path, bytes.clone());
            world.files_mut().set_mode(path, *mode);
        }
        if seed % 5 == 0 {
            world.set_faults(Faults {
                kill: Kill::AtStep(u64::try_from(world.trace().len()).unwrap() + seed % 40),
                ..Faults::NONE
            });
        }
        let _saved = world
            .run(async |sys| cache(sys).save(&result, &before).await)
            .finished();
        world.set_faults(Faults::NONE);
        if seed % 2 == 0 {
            damage(world, seed / 2);
        }
        world.files_mut().remove("/repo/c/dist");
        if seed % 7 == 1 {
            world.set_faults(Faults {
                kill: Kill::AtStep(u64::try_from(world.trace().len()).unwrap() + seed % 60),
                ..Faults::NONE
            });
        }
        let restored = world
            .run(async |sys| cache(sys).restore(&result, /* write */ true).await)
            .finished();
        world.set_faults(Faults::NONE);
        let files = world.files();
        let on_disk: BTreeMap<String, (Vec<u8>, u32)> = files
            .paths()
            .filter(|path| path.starts_with("/repo/c/dist"))
            .filter_map(|path| {
                let bytes = files.read(path)?.to_vec();
                let mode = files.mode(path)?;
                Some((path.to_string_lossy().into_owned(), (bytes, mode)))
            })
            .collect();
        match restored {
            Some(Restore::Done) => {
                whole.fetch_add(1, Ordering::Relaxed);
                assert_eq!(on_disk, saved, "a restore gives the saved files");
            }
            Some(_) => {
                nothing.fetch_add(1, Ordering::Relaxed);
                assert!(on_disk.is_empty(), "a restore that fails writes nothing");
            }
            None => assert!(
                on_disk
                    .iter()
                    .all(|(path, file)| saved.get(path) == Some(file)),
                "a killed restore writes only saved files"
            ),
        }
    });
    if sim::seeds().count() >= 50 {
        assert!(whole.load(Ordering::Relaxed) > 0, "some seeds restore");
        assert!(
            nothing.load(Ordering::Relaxed) > 0,
            "some seeds find a damaged cache"
        );
    }
}

/// A bucket that answers the entry of other inputs under the name of this
/// key, or an entry of a key that urepo never saved: the restore puts
/// nothing back, and warns one time.
#[test]
fn a_swapped_entry_of_the_bucket_counts_as_not_there() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let bucket = Memory::default();
    world
        .run(async |sys| {
            let outputs = dist();
            ran(
                &shared(sys, &bucket, true),
                &build(&task, "k1", &outputs),
                || write(sys, "/repo/c/dist/out", b"1"),
            )
            .await;
        })
        .finished()
        .unwrap();
    {
        let mut files = bucket.files.lock().unwrap();
        let first = files[&format!("tasks/{}.json", entry::name(&["k1"]))].clone();
        files.insert(format!("tasks/{}.json", entry::name(&["k2"])), first);
    }
    world.files_mut().remove("/cache");
    world.files_mut().remove("/repo/c/dist");
    let (restored, warnings) = world
        .run(async |sys| {
            let outputs = dist();
            let cache = shared(sys, &bucket, false);
            let restored = cache
                .restore(&build(&task, "k2", &outputs), /* write */ true)
                .await;
            (restored, cache.warnings())
        })
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Missing);
    assert_eq!(world.files().metadata("/repo/c/dist"), None);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains("fix:"), "{warnings:?}");
}

/// A restore that was killed leaves the temporary file of its write in the
/// output: it blocks no later restore, and it is never kept.
#[test]
fn a_temporary_file_that_a_killed_restore_left_blocks_nothing() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let left = "/repo/c/dist/.0123456789abcdef.partial";
    let restored = world
        .run(async |sys| {
            let cache = cache(sys);
            let outputs = dist();
            let result = build(&task, "k", &outputs);
            ran(&cache, &result, || write(sys, "/repo/c/dist/a", b"a")).await;
            write(sys, left, b"half");
            write(sys, "/repo/c/dist/a", b"changed by a restore");
            cache.restore(&result, /* write */ true).await
        })
        .finished()
        .unwrap();
    assert_eq!(
        restored,
        Restore::Blocked {
            path: "dist/a".to_owned()
        }
    );
    world.files_mut().remove("/repo/c/dist/a");
    let restored = world
        .run(async |sys| {
            let outputs = dist();
            cache(sys)
                .restore(&build(&task, "k", &outputs), /* write */ true)
                .await
        })
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Done);
    assert_eq!(world.files().read("/repo/c/dist/a"), Some(&b"a"[..]));
    let saved = kept(&mut world, "k", false).unwrap();
    assert!(saved.files.keys().all(|path| !path.ends_with(".partial")));
}

/// A folder of an output that a restore makes again comes back with the
/// permission bits that it had.
#[test]
fn a_folder_comes_back_with_the_mode_that_it_had() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let outputs = dist();
    let result = build(&task, "k", &outputs);
    let before = world
        .run(async |sys| cache(sys).list(&result).await.unwrap())
        .finished()
        .unwrap();
    world.files_mut().write("/repo/c/dist/keys/key", "secret");
    world.files_mut().set_mode("/repo/c/dist/keys/key", 0o600);
    world.files_mut().set_mode("/repo/c/dist/keys", 0o700);
    world.files_mut().set_mode("/repo/c/dist", 0o750);
    world
        .run(async |sys| cache(sys).save(&result, &before).await)
        .finished()
        .unwrap();
    world.files_mut().remove("/repo/c/dist");
    let restored = world
        .run(async |sys| cache(sys).restore(&result, /* write */ true).await)
        .finished()
        .unwrap();
    assert_eq!(restored, Restore::Done);
    let files = world.files();
    assert_eq!(files.mode("/repo/c/dist/keys/key"), Some(0o600));
    assert_eq!(files.folder_mode_of("/repo/c/dist/keys"), Some(0o700));
    assert_eq!(files.folder_mode_of("/repo/c/dist"), Some(0o750));
}

/// Two names that differ only in case cannot be put back on every disk:
/// the save keeps nothing, and warns one time with the name and the fix.
#[test]
fn an_output_that_urepo_cannot_keep_warns_one_time() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    let warnings = world
        .run(async |sys| {
            let cache = cache(sys);
            let outputs = dist();
            for key in ["k1", "k2"] {
                ran(&cache, &build(&task, key, &outputs), || {
                    write(sys, "/repo/c/dist/A.txt", b"upper");
                    write(sys, "/repo/c/dist/a.txt", b"lower");
                })
                .await;
            }
            cache.warnings()
        })
        .finished()
        .unwrap();
    assert!(kept(&mut world, "k1", false).is_none());
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        warnings[0].contains("dist/a.txt") && warnings[0].contains("fix:"),
        "{warnings:?}"
    );
}

/// Nothing that the cache keeps holds the path of the checkout that made
/// it, so a result restored in another checkout or on another machine
/// carries no folder of the first.
#[test]
fn nothing_kept_holds_the_path_of_the_checkout() {
    let mut world = World::new(7);
    world.files_mut().create_folder("/repo/c");
    let task = TaskName::new("c", "build");
    world
        .run(async |sys| {
            let cache = cache(sys);
            let outputs = dist();
            ran(&cache, &build(&task, "k", &outputs), || {
                write(sys, "/repo/c/dist/a", b"made")
            })
            .await;
            cache
                .set_last(&task, &serde_json::json!({"inputs": "x"}))
                .await;
        })
        .finished()
        .unwrap();
    let kept: Vec<PathBuf> = world
        .files()
        .paths()
        .filter(|path| path.starts_with("/cache"))
        .map(Path::to_path_buf)
        .collect();
    assert!(!kept.is_empty());
    for path in kept {
        if let Some(bytes) = world.files().read(&path) {
            let text = String::from_utf8_lossy(bytes);
            assert!(
                !text.contains(ROOT),
                "{} holds {ROOT}: {text}",
                path.display()
            );
        }
    }
}
