//! `golden/store.txt` and `golden/archive.txt`: the layout of the local
//! store and of `.urepo/local`, the bytes of a record, the names a shared
//! run gives the bucket's objects, and the bytes of an outputs archive and
//! of a blob (§5.1, §5.2, Listing 14).

use std::fmt::Write as _;
use std::path::Path;
use std::sync::Arc;

use urepo_core::run::TaskRunRequest;
use urepo_core::store::{Archive, ArchivedFile, Blob};
use urepo_sys::sim::{Bucket, World};

use crate::support::atlas::{self, LINUX};
use crate::support::golden;
use crate::support::store;
use crate::support::world::ROOT;

/// The bucket's address.
pub(crate) const BASE: &str = "https://s3.test/bucket";

/// The key of pull request 1042's jobs.
const PULL_REQUEST: &str = "AKIAPULLREQUEST";

/// The `atlas` world with `[store] remote` and the bucket, whose caller
/// writes under `pr/1042`.
pub(crate) fn shared_world(seed: u64) -> World {
    let mut world = atlas::world(seed, LINUX, Arc::default());
    let root = Path::new(ROOT).join(".urepo/urepo.toml");
    let text =
        String::from_utf8(world.files().read(&root).expect("a root file").to_vec()).expect("text");
    let text = text.replacen("\n[env]", "\n[store]\nremote = \"s3://bucket\"\n\n[env]", 1);
    world.files_mut().write(&root, text);
    world.serve(
        BASE,
        Bucket::new(BASE)
            .allow_read(PULL_REQUEST, "")
            .allow_write(PULL_REQUEST, "pr/1042/"),
    );
    world.set_variable("AWS_ENDPOINT_URL", "https://s3.test");
    world.set_variable("AWS_ACCESS_KEY_ID", PULL_REQUEST);
    world.set_variable("AWS_SECRET_ACCESS_KEY", "SECRET");
    store::write_to(&mut world, "pr/1042");
    world
}

#[test]
fn the_layout_of_the_stores_and_a_record() {
    let mut world = atlas::world(1, LINUX, Arc::default());
    atlas::run_all(&mut world);
    let mut text = String::from(
        "# files under /home/user/.urepo and /work/.urepo/local after every runnable task ran\n",
    );
    let files = world.files();
    let mut paths: Vec<String> = files
        .paths()
        .filter(|path| {
            path.starts_with("/home/user/.urepo") || path.starts_with("/work/.urepo/local")
        })
        .filter(|path| files.read(path).is_some())
        .map(|path| path.to_string_lossy().trim_end_matches('/').to_owned())
        .collect();
    paths.sort();
    paths.dedup();
    let mut record = None;
    for path in &paths {
        writeln!(text, "{path}").expect("a string");
        if record.is_none() && path.contains("/v1/records/") && path.ends_with(".json") {
            record = Some(path.clone());
        }
    }
    let record = record.expect("a run writes a record");
    let bytes = files.read(&record).expect("the record");
    let current = format!(r#""urepo":"{}""#, env!("CARGO_PKG_VERSION"));
    let body = String::from_utf8_lossy(bytes).replacen(&current, r#""urepo":"<version>""#, 1);
    writeln!(text, "\n# the bytes of {record}\n{body}").expect("a string");

    let mut shared = shared_world(1);
    atlas::run(&mut shared, "build", &TaskRunRequest::default());
    atlas::run(&mut shared, "test", &TaskRunRequest::default());
    let bucket = shared
        .service_mut::<Bucket>(BASE)
        .expect("the bucket is served");
    text.push_str("\n# the bucket's objects after `urepo run build` and `urepo run test` on pull request 1042\n");
    let mut keys: Vec<&str> = bucket.keys().collect();
    keys.sort_unstable();
    for key in keys {
        writeln!(text, "{key}").expect("a string");
    }
    golden::assert_golden("store.txt", &text);
}

#[test]
fn the_bytes_of_an_outputs_archive_and_a_blob() {
    let files = [
        ArchivedFile {
            path: "dist/report.txt".to_owned(),
            executable: false,
            bytes: b"the vocabulary holds 3 words\n".to_vec(),
        },
        ArchivedFile {
            path: "bin/run".to_owned(),
            executable: true,
            bytes: b"#!/bin/sh\necho run\n".to_vec(),
        },
        ArchivedFile {
            path: "dist/nested/deep/data.json".to_owned(),
            executable: false,
            bytes: b"{\"words\":3}\n".to_vec(),
        },
    ];
    let archive = Archive::from_files(&files);
    let blob = Blob::new(b"the contents of one output\n");
    let mut text = String::new();
    writeln!(
        text,
        "archive of dist/report.txt, bin/run (executable), dist/nested/deep/data.json"
    )
    .expect("a string");
    writeln!(text, "hash    {}", archive.hash()).expect("a string");
    writeln!(text, "length  {}", archive.bytes().len()).expect("a string");
    writeln!(text, "header  {}", hex(&archive.bytes()[..512])).expect("a string");
    writeln!(text, "\nblob of \"the contents of one output\\n\"").expect("a string");
    writeln!(text, "name    {}", blob.hash()).expect("a string");
    let stored = blob.stored();
    writeln!(text, "first   {}", hex(&stored[..16.min(stored.len())])).expect("a string");
    golden::assert_golden("archive.txt", &text);
}

/// `bytes` as lowercase hex, 64 digits to a line after the first.
fn hex(bytes: &[u8]) -> String {
    let digits: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
    let lines: Vec<&str> = digits
        .as_bytes()
        .chunks(64)
        .map(|chunk| std::str::from_utf8(chunk).expect("hex digits"))
        .collect();
    lines.join("\n        ")
}
