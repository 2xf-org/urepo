//! The switch to the `urepo` a workspace pins: when it happens, and that the
//! release is checked against its `SHA256SUMS` before anything is written.

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest as _, Sha256};
use urepo_old_core::model::Version;
use urepo_old_core::tool::{ToolError, pinned_urepo};
use urepo_old_core::{Error, Fault};
use urepo_sys::Response;
use urepo_sys::sim::{Outcome, World};

const BASE: &str = "https://github.com/2xf-org/urepo/releases/download/v0.2.0";
const NAME: &str = "urepo-v0.2.0-x86_64-unknown-linux-gnu";

type Requests = Arc<Mutex<Vec<String>>>;

/// A `.tar.gz` of the release, the command in a folder of the archive's name.
fn archive() -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let mut header = tar::Header::new_gnu();
    header.set_size(5);
    header.set_mode(0o755);
    builder
        .append_data(&mut header, format!("{NAME}/urepo"), &b"0.2.0"[..])
        .expect("an entry in memory");
    builder
        .into_inner()
        .expect("a finished archive")
        .finish()
        .expect("a finished stream")
}

fn hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// `SHA256SUMS` as the release workflow writes it, listing `digest` for the
/// Linux archive.
fn sums(digest: &str) -> Vec<u8> {
    let mut text = Vec::new();
    writeln!(text, "{digest}  {NAME}.tar.gz").expect("in memory");
    writeln!(
        text,
        "{}  urepo-v0.2.0-x86_64-pc-windows-msvc.zip",
        "0".repeat(64)
    )
    .expect("in memory");
    text
}

/// A world with a workspace at `/work` that pins `pinned`, whose network
/// serves `files` by address, and the addresses it was asked for.
fn world(pinned: &str, files: Vec<(String, Vec<u8>)>) -> (World, Requests) {
    let mut world = World::new(1);
    world.files_mut().write(
        "/work/.urepo/urepo.toml",
        format!("[workspace]\nname  = \"cloud\"\nurepo = \"{pinned}\"\n").as_bytes(),
    );
    world.files_mut().create_folder("/work/apps/api");
    let requests = Requests::default();
    let log = Arc::clone(&requests);
    world.serve("https://", move |request: &urepo_sys::Request, _| {
        log.lock().expect("a test's lock").push(request.url.clone());
        let found = files.iter().find(|(url, _)| *url == request.url);
        Response {
            status: if found.is_some() { 200 } else { 404 },
            headers: Vec::new(),
            body: found.map(|(_, body)| body.clone()).unwrap_or_default(),
        }
    });
    (world, requests)
}

fn release() -> Vec<(String, Vec<u8>)> {
    let archive = archive();
    vec![
        (format!("{BASE}/SHA256SUMS"), sums(&hex(&archive))),
        (format!("{BASE}/{NAME}.tar.gz"), archive),
    ]
}

fn switch(world: &mut World, folder: &str) -> Result<Option<PathBuf>, Error> {
    let running: Version = "0.1.0".parse().expect("a version");
    match world.run(async |sys| pinned_urepo(sys, Path::new(folder), &running).await) {
        Outcome::Finished(result) => result,
        Outcome::Killed => panic!("the run was killed"),
    }
}

fn count(requests: &Requests) -> usize {
    requests.lock().expect("a test's lock").len()
}

#[test]
fn a_workspace_that_pins_another_version_runs_it_from_the_home_folder() {
    let (mut world, requests) = world("0.2.0", release());
    let program = switch(&mut world, "/work/apps/api")
        .expect("the release installs")
        .expect("another version is pinned");
    assert_eq!(
        program,
        PathBuf::from(format!("/home/user/.urepo/versions/0.2.0/{NAME}/urepo"))
    );
    let binary = world
        .files()
        .metadata(program.to_str().expect("a text path"))
        .expect("the command is unpacked");
    assert!(binary.executable);
    assert_eq!(count(&requests), 2);
    let again = switch(&mut world, "/work").expect("installed");
    assert_eq!(again, Some(program));
    assert_eq!(
        count(&requests),
        2,
        "an installed version is not fetched again"
    );
}

#[test]
fn a_version_folder_without_the_command_is_installed_again() {
    let (mut world, requests) = world("0.2.0", release());
    world
        .files_mut()
        .write("/home/user/.urepo/versions/0.2.0/urepo", b"older layout");
    let program = switch(&mut world, "/work")
        .expect("the release installs")
        .expect("another version is pinned");
    assert!(
        world
            .files()
            .metadata(program.to_str().expect("a text path"))
            .is_some(),
        "the command is unpacked"
    );
    assert!(
        world
            .files()
            .metadata("/home/user/.urepo/versions/0.2.0/urepo")
            .is_none(),
        "the older folder is replaced whole"
    );
    assert_eq!(count(&requests), 2);
}

#[test]
fn the_running_version_or_no_workspace_runs_this_urepo() {
    let (mut world, requests) = world("0.1.0", release());
    assert_eq!(switch(&mut world, "/work").expect("no switch"), None);
    assert_eq!(switch(&mut world, "/elsewhere").expect("no switch"), None);
    assert_eq!(count(&requests), 0);
}

#[test]
fn an_archive_that_does_not_match_its_sums_installs_nothing() {
    let mut files = release();
    files[0].1 = sums(&"a".repeat(64));
    let (mut world, _) = world("0.2.0", files);
    let error = switch(&mut world, "/work").expect_err("the digest differs");
    assert!(
        error
            .to_string()
            .contains("does not match SHA256SUMS: expected sha256:aaaa"),
        "{error}"
    );
    assert_eq!(error.exit_status().code(), 4);
    assert!(
        world
            .files()
            .paths()
            .all(|path| !path.ends_with("urepo") || !path.starts_with("/home/user/.urepo/versions")),
        "nothing is installed"
    );
}

#[test]
fn a_version_without_a_release_or_an_archive_for_the_platform_says_so() {
    let (mut empty, _) = world("0.2.0", Vec::new());
    let error = switch(&mut empty, "/work").expect_err("no release");
    assert!(
        matches!(error, Error::Tool(ToolError::NoUrepoRelease { .. })),
        "{error:?}"
    );
    assert_eq!(error.exit_status().code(), 2);

    let (mut macos, _) = world("0.2.0", release());
    macos.set_platform("macos-x86_64".parse().expect("a platform"));
    let error = switch(&mut macos, "/work").expect_err("no archive");
    assert_eq!(
        error.to_string(),
        "urepo 0.2.0 has no archive urepo-v0.2.0-x86_64-apple-darwin.tar.gz for macos-x86_64"
    );
}
