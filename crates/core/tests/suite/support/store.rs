//! The store in a simulated world: the local store under the home folder,
//! machines that reach one bucket with different credentials, and the
//! invariants of Table 9 and §5.2 checked over the files and the bucket.

use std::mem;
use std::path::{Path, PathBuf};
use std::time::Duration;

use urepo_core::key::Key;
use urepo_core::model::{Hash, StoreSettings, TaskAddress};
use urepo_core::store::{
    Archive, ArchivedFile, Blob, Disk, Failure, Finished, LocalStore, Record, Sharing, StoreError,
    WorkspaceStore,
};
use urepo_sys::sim::{Bucket, Files, World};
use urepo_sys::{Sys, Timestamp};

/// The local store of a new world, whose home folder is `/home/user`.
pub(crate) const STORE: &str = "/home/user/.urepo/store";

/// A key that stands for the task `number`.
pub(crate) fn key(number: u64) -> Key {
    Key::from_hash(Hash::of(&number.to_le_bytes()))
}

pub(crate) fn task() -> TaskAddress {
    "hub/api:test"
        .parse()
        .expect("the test writes a valid value")
}

/// A finished run of `task` under `key` that printed `log`.
pub(crate) fn finished<'a>(key: Key, task: &'a TaskAddress, log: &'a [u8]) -> Finished<'a> {
    Finished {
        key,
        task,
        log,
        duration: Duration::from_millis(112_400),
        runner: "linux-8cpu",
        finished: Timestamp::from_unix(Duration::from_secs(1_796_133_731)),
    }
}

/// Where the record of `key` lives.
pub(crate) fn record_path(key: &Key) -> PathBuf {
    let hex = key.hex();
    Path::new(STORE).join(format!("v1/records/{}/{hex}.json", &hex[..2]))
}

/// Where the blob `hash` lives.
pub(crate) fn blob_path(hash: &Hash) -> PathBuf {
    let hex = hash.hex();
    Path::new(STORE).join(format!("v1/blobs/{}/{hex}", &hex[..2]))
}

/// The records in the store, by path.
pub(crate) fn records(files: &Files) -> Vec<(PathBuf, Option<Record>)> {
    entries(files, "v1/records/", Record::parse)
}

/// The failures in the store, by path.
pub(crate) fn failures(files: &Files) -> Vec<(PathBuf, Option<Failure>)> {
    entries(files, "v1/failures/", Failure::parse)
}

fn entries<T>(
    files: &Files,
    folder: &str,
    parse: impl Fn(&[u8]) -> Option<T>,
) -> Vec<(PathBuf, Option<T>)> {
    let prefix = Path::new(STORE).join(folder);
    files
        .paths()
        .filter(|path| path.starts_with(&prefix) && !path.to_string_lossy().contains(".partial"))
        .filter_map(|path| Some((path.to_path_buf(), files.read(path)?)))
        .map(|(path, bytes)| {
            let parsed = parse(bytes);
            (path, parsed)
        })
        .collect()
}

/// Every byte of every file under `v1/`.
pub(crate) fn bytes(files: &Files) -> u64 {
    let version = Path::new(STORE).join("v1");
    files
        .paths()
        .filter(|path| path.starts_with(&version))
        .filter_map(|path| files.read(path))
        .map(|bytes| bytes.len() as u64)
        .sum()
}

/// Whether the blob `hash` is in the store and holds what its name says.
pub(crate) fn blob_is_whole(files: &Files, hash: &Hash) -> bool {
    files
        .read(blob_path(hash))
        .and_then(|stored| Blob::open(hash, stored))
        .is_some()
}

/// Table 9 for the store's own writes: every record and failure is whole
/// JSON, and each blob it names is present and whole. Writes are atomic and
/// a record follows its blobs, so a kill or a failed write anywhere keeps
/// this true.
pub(crate) fn assert_invariants(files: &Files) {
    for (path, record) in records(files) {
        let record = record.unwrap_or_else(|| panic!("{} is not a record", path.display()));
        assert_eq!(
            path,
            record_path(&record.key),
            "a record lives under its key"
        );
        for hash in record.blobs() {
            assert!(
                blob_is_whole(files, &hash),
                "{} names the missing blob {hash}",
                path.display()
            );
        }
    }
    for (path, failure) in failures(files) {
        let failure = failure.unwrap_or_else(|| panic!("{} is not a failure", path.display()));
        assert!(
            blob_is_whole(files, &failure.log),
            "{} names the missing blob {}",
            path.display(),
            failure.log
        );
    }
}

/// Where the bucket is served, in the path-style of a service with an
/// endpoint.
pub(crate) const BASE: &str = "https://s3.test/bucket";

/// The access key of a job on the main branch, which writes `trusted`.
pub(crate) const MAIN: &str = "AKIAMAINBRANCH";
/// The access key of a pull request job, which writes `pr/1042`.
pub(crate) const PULL_REQUEST: &str = "AKIAPULLREQUEST";
/// The access key of a laptop, which reads and writes nothing remote.
pub(crate) const LAPTOP: &str = "AKIALAPTOPREAD";
/// What no trace, error or view may show.
pub(crate) const SECRET: &str = "SECRETACCESSKEYVALUE";
pub(crate) const TOKEN: &str = "SESSIONTOKENVALUE";

/// The bucket of the tests, with the three grants of §5.2: every identity
/// reads, the main branch writes `trusted/`, a pull request writes `pr/`.
pub(crate) fn bucket() -> Bucket {
    Bucket::new(BASE)
        .allow_read(MAIN, "")
        .allow_read(PULL_REQUEST, "")
        .allow_read(LAPTOP, "")
        .allow_write(MAIN, "trusted/")
        .allow_write(PULL_REQUEST, "pr/")
}

/// The `[store]` table of a workspace whose remote is `s3://bucket`.
pub(crate) fn settings() -> StoreSettings {
    StoreSettings {
        remote: Some("s3://bucket".to_owned()),
        ..StoreSettings::default()
    }
}

/// A machine: a new world with the bucket served, whose caller has the key
/// `access_key_id` and, when `write` is set, the GitHub Actions event that
/// writes to that prefix.
pub(crate) fn machine(seed: u64, access_key_id: &str, write: Option<&str>) -> World {
    let mut world = World::new(seed);
    world.serve(BASE, bucket());
    configure(&mut world, access_key_id, write);
    world
}

/// Gives the caller of `world` a key and, when `write` is set, the GitHub
/// Actions event that writes to that prefix.
pub(crate) fn configure(world: &mut World, access_key_id: &str, write: Option<&str>) {
    world.set_variable("AWS_ENDPOINT_URL", "https://s3.test");
    world.set_variable("AWS_ACCESS_KEY_ID", access_key_id);
    world.set_variable("AWS_SECRET_ACCESS_KEY", SECRET);
    world.set_variable("AWS_SESSION_TOKEN", TOKEN);
    if let Some(write) = write {
        write_to(world, write);
    }
}

/// The event file of a pull request's run.
const EVENT: &str = "/runner/event.json";

/// Makes the caller of `world` a job of GitHub Actions in `acme/shop` whose
/// event writes to `prefix`: a push to `main` for `trusted`, and pull request
/// `<number>` from a branch of `acme/shop` for `pr/<number>`.
pub(crate) fn write_to(world: &mut World, prefix: &str) {
    world.set_variable("GITHUB_ACTIONS", "true");
    world.set_variable("GITHUB_REPOSITORY", "acme/shop");
    if prefix == "trusted" {
        world.set_variable("GITHUB_EVENT_NAME", "push");
        world.set_variable("GITHUB_REF", "refs/heads/main");
        return;
    }
    let number = prefix
        .strip_prefix("pr/")
        .expect("the test writes `trusted` or `pr/<number>`");
    pull_request(world, number, "acme/shop");
}

/// Makes the caller of `world` a job of GitHub Actions for pull request 7 of
/// `acme/shop` from a fork, which writes to no prefix.
pub(crate) fn from_fork(world: &mut World) {
    world.set_variable("GITHUB_ACTIONS", "true");
    world.set_variable("GITHUB_REPOSITORY", "acme/shop");
    pull_request(world, "7", "mallory/shop");
}

/// The `pull_request` event of pull request `number` from a branch of `head`.
fn pull_request(world: &mut World, number: &str, head: &str) {
    world.set_variable("GITHUB_EVENT_NAME", "pull_request");
    world.set_variable("GITHUB_REF", format!("refs/pull/{number}/merge"));
    world.set_variable("GITHUB_EVENT_PATH", EVENT);
    let event = format!(
        r#"{{"pull_request":{{"number":{number},"head":{{"repo":{{"full_name":"{head}"}}}},"user":{{"login":"alice"}}}}}}"#
    );
    world.files_mut().write(EVENT, event);
}

/// Moves the bucket's objects from the world of one machine to another, as
/// the bucket outlives the machines that use it.
pub(crate) fn carry(from: &mut World, to: &mut World) {
    let objects = mem::replace(bucket_of(from), Bucket::new(BASE));
    *bucket_of(to) = objects;
}

/// The bucket in `world`.
pub(crate) fn bucket_of(world: &mut World) -> &mut Bucket {
    world
        .service_mut::<Bucket>(BASE)
        .expect("the machine reaches the bucket")
}

/// The outputs of a run that printed `log`: one file that tells them apart.
pub(crate) fn outputs(log: &str) -> Archive {
    Archive::from_files(&[ArchivedFile {
        path: "dist/app".to_owned(),
        executable: false,
        bytes: format!("built by {log}").into_bytes(),
    }])
}

/// The store of `sys` over its own home folder.
pub(crate) fn open<'sys>(sys: &'sys dyn Sys) -> WorkspaceStore<'sys> {
    WorkspaceStore::open(sys, &settings(), "main").expect("the settings are valid")
}

/// A store whose local store is in `home`, so that two machines can share one
/// world and race.
pub(crate) fn open_at<'sys>(sys: &'sys dyn Sys, home: &str) -> WorkspaceStore<'sys> {
    let local = LocalStore::new(Disk::new(sys, format!("{home}/store").into()));
    WorkspaceStore::new(sys, local, &settings(), "main").expect("the settings are valid")
}

/// Records the success of the task under `key(number)`, which printed
/// `log`, as the scheduler does.
pub(crate) async fn succeed(
    store: &WorkspaceStore<'_>,
    number: u64,
    log: &str,
    sharing: Sharing,
) -> Result<Record, StoreError> {
    let address = task();
    let run = Finished {
        key: key(number),
        task: &address,
        log: log.as_bytes(),
        duration: Duration::from_millis(1500),
        runner: "linux-8cpu",
        finished: Timestamp::from_unix(Duration::from_secs(1_796_133_731)),
    };
    store.record_success(&run, &outputs(log), sharing).await
}

/// The text of the log that `record` names, from the local store of `store`.
pub(crate) async fn log_of(store: &WorkspaceStore<'_>, record: &Record) -> String {
    let log = store
        .log(&record.log)
        .await
        .expect("the fault-free world allows it")
        .expect("a lookup that hit copied the log");
    String::from_utf8(log).expect("the test logs text")
}

/// The keys of the bucket under `prefix`.
pub(crate) fn keys(bucket: &Bucket, prefix: &str) -> Vec<String> {
    bucket
        .keys()
        .filter(|key| key.starts_with(prefix))
        .map(str::to_owned)
        .collect()
}

/// §5.2 for the bucket: every record parses, lives under its key, and
/// names blobs that are present and whole.
pub(crate) fn assert_readable(bucket: &Bucket) {
    for name in bucket.keys().filter(|name| name.contains("/v1/records/")) {
        let record = bucket
            .object(name)
            .and_then(Record::parse)
            .unwrap_or_else(|| panic!("{name} is not a record"));
        let (prefix, _) = name
            .split_once("/v1/records/")
            .expect("the name was filtered for it");
        assert!(
            name.ends_with(&format!("{}.json", record.key.hex())),
            "{name} is not under its key"
        );
        for hash in record.blobs() {
            let hex = hash.hex();
            let blob = format!("{prefix}/v1/blobs/{}/{hex}", &hex[..2]);
            let whole = bucket
                .object(&blob)
                .and_then(|stored| Blob::open(&hash, stored))
                .is_some();
            assert!(whole, "{name} names the blob {blob}, which is not there");
        }
    }
}

/// A blob in the local store of `world`.
pub(crate) fn a_blob_file(world: &mut World) -> PathBuf {
    let files = world.files();
    files
        .paths()
        .find(|path| path.to_string_lossy().contains("/v1/blobs/") && files.read(path).is_some())
        .expect("the write left blobs")
        .to_path_buf()
}
