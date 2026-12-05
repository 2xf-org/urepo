//! The errors of contract C2 that need the projects of a repository. Each
//! case is `crates/core/tests/file_errors/cases/<name>.toml` as the
//! `urepo.toml` of `acme`, and `urepo list` must print the error of
//! `<name>.txt` and exit with 2.

use std::fs;
use std::path::{Path, PathBuf};

use crate::support::Repo;

fn cases() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../core/tests/file_errors/cases")
}

/// The error of the case `name`.
fn error(name: &str) -> String {
    fs::read_to_string(cases().join(format!("{name}.txt"))).expect("the error is there")
}

/// The input of the case `name`.
fn input(name: &str) -> String {
    fs::read_to_string(cases().join(format!("{name}.toml"))).expect("the input is there")
}

/// Writes the input of `name` at `path` of `acme`, and checks the error.
fn case_at(name: &str, path: &str) {
    let mut repo = Repo::acme();
    repo.write(path, &input(name));
    repo.commit(name);
    let run = repo.urepo(&["list"]);
    assert_eq!(run.err, error(name), "{name}");
    assert_eq!(run.status, 2, "{name}");
}

#[test]
fn unknown_key_in_project_deploy() {
    case_at("unknown-key-in-project-deploy", "urepo.toml");
}

#[test]
#[ignore = "K9: the slice names no close project"]
fn needs_unknown_project() {
    case_at("needs-unknown-project", "urepo.toml");
}

#[test]
#[ignore = "K1: the slice does not check without"]
fn without_not_a_link() {
    case_at("without-not-a-link", "urepo.toml");
}

#[test]
#[ignore = "K1: the slice does not name the two links of a cycle"]
fn needs_cycle() {
    case_at("needs-cycle", "urepo.toml");
}

#[test]
#[ignore = "K9: the slice does not check that a table of a project matches a project"]
fn project_matches_no_project() {
    case_at("project-matches-no-project", "urepo.toml");
}

#[test]
#[ignore = "K9: the slice refuses a project's own urepo.toml as not built yet"]
fn urepo_toml_below_root() {
    case_at("urepo-toml-below-root", "a/urepo.toml");
}
