//! The `urepo` script (§3.2) on a real disk and a real shell, against a release
//! archive served from a `file://` address. Nothing reaches the network.
#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests run the `urepo` script on a real disk"
)]

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::PathBuf;

use flate2::Compression;
use flate2::write::GzEncoder;
use sha2::{Digest, Sha256};
use urepo_core::tool::UREPO_SCRIPT;
use urepo_sys::real::Real;
use urepo_sys::{Architecture, Command, Input, OperatingSystem, Output, Sys};

const VERSION: &str = "0.1.0";

/// A repository with the script, a fake release, and a home folder.
struct Repository {
    real: Real,
    folder: tempfile::TempDir,
    platform: String,
    target: &'static str,
}

fn target(real: &Real) -> (&'static str, String) {
    let platform = real.platform();
    let target = match (platform.operating_system, platform.architecture) {
        (OperatingSystem::Linux, Architecture::X86_64) => "x86_64-unknown-linux-gnu",
        (OperatingSystem::Linux, Architecture::Aarch64) => "aarch64-unknown-linux-gnu",
        (OperatingSystem::Macos, Architecture::X86_64) => "x86_64-apple-darwin",
        (OperatingSystem::Macos, Architecture::Aarch64) => "aarch64-apple-darwin",
        (OperatingSystem::Windows, _) => panic!("the script runs on Unix"),
    };
    (target, platform.to_string())
}

/// A release archive whose `urepo` prints its arguments.
fn release(name: &str) -> Vec<u8> {
    let mut builder = tar::Builder::new(GzEncoder::new(Vec::new(), Compression::fast()));
    let script = "#!/bin/sh\necho \"fake urepo $*\"\n";
    let mut header = tar::Header::new_gnu();
    header.set_size(script.len() as u64);
    header.set_mode(0o755);
    builder
        .append_data(&mut header, format!("{name}/urepo"), script.as_bytes())
        .expect("an entry in memory");
    builder
        .into_inner()
        .expect("a finished archive")
        .finish()
        .expect("a finished stream")
}

fn sha256(bytes: &[u8]) -> String {
    let mut hex = String::new();
    for byte in Sha256::digest(bytes) {
        write!(hex, "{byte:02x}").expect("a string");
    }
    hex
}

impl Repository {
    /// Writes the script, `.urepo/urepo.toml`, a lock file with `checksum` for this
    /// platform, and the release under `releases/v0.1.0`.
    fn new(checksum: impl FnOnce(&[u8]) -> String) -> Self {
        let real = Real::new().expect("the runtime starts");
        let folder = tempfile::tempdir().expect("a temporary folder");
        let (target, platform) = target(&real);
        let name = format!("urepo-v{VERSION}-{target}");
        let archive = release(&name);
        let root = folder.path().join("repository");
        real.write_new(&root.join("urepo"), UREPO_SCRIPT.as_bytes())
            .expect("writes the script");
        real.set_executable(&root.join("urepo"), true)
            .expect("makes the script executable");
        real.write_new(
            &root.join(".urepo/urepo.toml"),
            format!("[workspace]\nname = \"cloud\"\nurepo = \"{VERSION}\"\n").as_bytes(),
        )
        .expect("writes the root file");
        let lock = format!(
            "v = 1\n\n[urepo]\nversion = \"{VERSION}\"\n\n[urepo.checksums]\n\
             other-x86_64 = \"sha256:{}\"\n{platform} = \"sha256:{}\"\n",
            "1".repeat(64),
            checksum(&archive)
        );
        real.write_new(&root.join(".urepo/urepo.lock"), lock.as_bytes())
            .expect("writes the lock file");
        real.write_new(
            &folder
                .path()
                .join(format!("releases/v{VERSION}/{name}.tar.gz")),
            &archive,
        )
        .expect("writes the release");
        Self {
            real,
            folder,
            platform,
            target,
        }
    }

    fn root(&self) -> PathBuf {
        self.folder.path().join("repository")
    }

    fn installed(&self) -> PathBuf {
        self.folder
            .path()
            .join(format!("home/.urepo/versions/{VERSION}/urepo"))
    }

    /// Replaces a file of the repository.
    fn rewrite(&self, name: &str, text: &str) {
        let path = self.root().join(name);
        self.real.remove(&path).expect("removes the file");
        self.real
            .write_new(&path, text.as_bytes())
            .expect("writes the file");
    }

    /// Runs `./urepo <arguments>` and returns its status, output and errors.
    fn run(&self, arguments: &[&str]) -> (Option<i32>, String, String) {
        let home = self.folder.path().join("home");
        self.real.create_folder(&home).expect("a home folder");
        let variables = BTreeMap::from([
            ("PATH".to_owned(), "/usr/bin:/bin".to_owned()),
            ("HOME".to_owned(), home.to_string_lossy().into_owned()),
            (
                "UREPO_RELEASES".to_owned(),
                format!("file://{}", self.folder.path().join("releases").display()),
            ),
        ]);
        let command = Command {
            program: "sh".to_owned(),
            arguments: std::iter::once("./urepo")
                .chain(arguments.iter().copied())
                .map(str::to_owned)
                .collect(),
            folder: self.root(),
            variables,
            input: Input::Closed,
            output: Output::Captured,
        };
        self.real.block_on(async {
            let mut child = self.real.spawn(command).expect("sh starts");
            let finished = child.finish().await.expect("the script ends");
            (
                finished.exit.status,
                String::from_utf8_lossy(&finished.stdout()).into_owned(),
                String::from_utf8_lossy(&finished.stderr()).into_owned(),
            )
        })
    }
}

#[test]
fn the_script_downloads_verifies_unpacks_and_runs_the_pinned_release() {
    let repository = Repository::new(sha256);
    let (status, out, error) = repository.run(&["task", "run", "hub:test"]);
    assert_eq!(status, Some(0), "{error}");
    assert_eq!(out, "fake urepo task run hub:test\n");
    assert!(repository.installed().exists());
    let versions = repository.folder.path().join("home/.urepo/versions");
    let leftovers: Vec<String> = repository
        .real
        .list(&versions)
        .expect("lists")
        .into_iter()
        .map(|entry| entry.name)
        .collect();
    assert_eq!(leftovers, [VERSION]);
}

#[test]
fn the_second_run_uses_the_unpacked_release_without_the_download() {
    let repository = Repository::new(sha256);
    repository.run(&["first"]);
    repository
        .real
        .remove(&repository.folder.path().join("releases"))
        .expect("removes releases");
    let (status, out, error) = repository.run(&["second"]);
    assert_eq!(status, Some(0), "{error}");
    assert_eq!(out, "fake urepo second\n");
}

#[test]
fn a_checksum_that_does_not_match_stops_the_script_and_installs_nothing() {
    let repository = Repository::new(|_| "0".repeat(64));
    let (status, out, error) = repository.run(&["task"]);
    assert_eq!(status, Some(2));
    assert_eq!(out, "");
    assert!(
        error.starts_with("urepo: ") && error.contains("does not match .urepo/urepo.lock"),
        "{error}"
    );
    assert!(error.contains(&format!("expected sha256:{}", "0".repeat(64))));
    assert!(!repository.installed().exists());
}

#[test]
fn a_lock_file_without_this_platform_says_which_platform() {
    let repository = Repository::new(sha256);
    repository.rewrite(
        ".urepo/urepo.lock",
        "v = 1\n\n[urepo.checksums]\nother-x86_64 = \"sha256:aa\"\n",
    );
    let (status, _, error) = repository.run(&["task"]);
    assert_eq!(status, Some(2));
    assert!(
        error.contains(&format!("no sha256 checksum for {}", repository.platform)),
        "{error}"
    );
}

#[test]
fn a_root_file_without_the_pin_is_refused() {
    let repository = Repository::new(sha256);
    repository.rewrite(".urepo/urepo.toml", "[workspace]\nname = \"cloud\"\n");
    let (status, _, error) = repository.run(&["task"]);
    assert_eq!(status, Some(2));
    assert!(error.contains("has no urepo = \"x.y.z\" key"), "{error}");
}

#[test]
fn a_release_that_cannot_be_downloaded_names_the_address() {
    let repository = Repository::new(sha256);
    repository
        .real
        .remove(&repository.folder.path().join("releases"))
        .expect("removes releases");
    let (status, _, error) = repository.run(&["task"]);
    assert_eq!(status, Some(2));
    assert!(
        error.contains("cannot download file://") && error.contains(repository.target),
        "{error}"
    );
}

/// `urepo config init` writes the script with the root file; the init tests cover that it is
/// executable and never written over an existing file.
#[test]
fn the_script_is_a_posix_shell_script() {
    assert!(UREPO_SCRIPT.starts_with("#!/bin/sh\n"));
}
