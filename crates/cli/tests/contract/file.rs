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
fn needs_unknown_project() {
    case_at("needs-unknown-project", "urepo.toml");
}

#[test]
fn without_not_a_link() {
    case_at("without-not-a-link", "urepo.toml");
}

#[test]
fn needs_cycle() {
    case_at("needs-cycle", "urepo.toml");
}

#[test]
fn project_matches_no_project() {
    case_at("project-matches-no-project", "urepo.toml");
}

#[test]
fn folder_holds_no_project() {
    case_at("folder-holds-no-project", "urepo.toml");
}

#[test]
fn task_removed_not_there() {
    case_at("task-removed-not-there", "urepo.toml");
}

#[test]
fn urepo_toml_below_root() {
    case_at("urepo-toml-below-root", "a/urepo.toml");
}

/// `urepo check` names a problem of the file with its line and its fix, and
/// exits with 1, where every other command refuses the file with 2.
#[test]
fn check_names_a_problem_of_the_file_and_exits_with_one() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.write("urepo.toml", &input("needs-unknown-project"));
    repo.commit("needs");
    let run = repo.urepo(&["check"]);
    assert_eq!(run.out, error("needs-unknown-project"), "{}", run.both());
    assert_eq!(run.status, 1);
    let run = repo.urepo(&["check", "--json"]);
    let printed: serde_json::Value = serde_json::from_str(&run.out).expect("urepo prints JSON");
    assert_eq!(printed["problems"][0]["line"], 15);
    assert_eq!(printed["problems"][0]["file"], "urepo.toml");
}
