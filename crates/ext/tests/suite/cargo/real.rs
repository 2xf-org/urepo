//! The `cargo` extension against this repository, with the real `Sys` and the
//! real `cargo`. It skips itself when `cargo` is not on the caller's `PATH`.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests run the real `cargo` and say when they skip"
)]

use std::path::Path;

use urepo_core::extension::{DiscoverRequest, Extension, MessageVersion};
use urepo_ext::Cargo;
use urepo_sys::real::Real;
use urepo_sys::{Command, Input, Output, Sys, Variables};

/// Whether `cargo --version` runs on the caller's `PATH`.
fn cargo_runs(real: &Real) -> bool {
    let variables = Variables::only(
        real,
        &[
            "PATH",
            "HOME",
            "USERPROFILE",
            "CARGO_HOME",
            "RUSTUP_HOME",
            "RUSTUP_TOOLCHAIN",
            "TEMP",
            "TMP",
            "PATHEXT",
        ],
    )
    .into();
    let command = Command {
        program: "cargo".to_owned(),
        arguments: vec!["--version".to_owned()],
        folder: Path::new(env!("CARGO_MANIFEST_DIR")).to_path_buf(),
        variables,
        input: Input::Closed,
        output: Output::Captured,
    };
    let Ok(mut child) = real.spawn(command) else {
        return false;
    };
    real.block_on(async {
        child
            .finish()
            .await
            .is_ok_and(|finished| finished.exit.success())
    })
}

#[test]
fn the_repository_has_its_crates_and_the_edge_from_core_to_sys() {
    let real = Real::new().expect("the runtime starts");
    if !cargo_runs(&real) {
        eprintln!("skipped: cargo is not on the PATH");
        return;
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .nth(2)
        .expect("this crate is two folders below the repository root");
    let request = DiscoverRequest {
        v: MessageVersion,
        root: root.to_string_lossy().into_owned(),
    };
    let cargo = Cargo::new(root);
    let answer = real
        .block_on(cargo.discover(&real, &request))
        .expect("cargo metadata runs")
        .expect("the repository has a root manifest");
    let paths: Vec<&str> = answer
        .projects
        .iter()
        .map(|project| project.path.as_str())
        .collect();
    for crate_folder in [
        "crates/cli",
        "crates/core",
        "crates/ext",
        "crates/sys",
        "crates/policies",
    ] {
        assert!(
            paths.contains(&crate_folder),
            "{crate_folder} is missing from {paths:?}"
        );
    }
    let core = answer
        .projects
        .iter()
        .find(|project| project.path == "crates/core")
        .expect("core is a project");
    assert_eq!(core.depends, ["crates/sys"]);
    assert!(answer.read.contains(&"Cargo.toml".to_owned()));
}
