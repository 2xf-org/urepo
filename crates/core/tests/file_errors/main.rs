//! Contract C2: the file.
//!
//! The file of `acme` and a file with every key of the design load. Each
//! wrong thing in a `urepo.toml` gives an error that names the file, the
//! line, and the fix. Each case is one input, `cases/<name>.toml`, and its
//! error, `cases/<name>.txt`. The cases that need the projects of a
//! repository run in `crates/cli/tests/contract/file.rs`. `README.md` holds
//! every key of the design with its type.

#![allow(
    clippy::disallowed_methods,
    reason = "the test reads its cases from the disk"
)]

use std::fs;
use std::path::{Path, PathBuf};

use urepo_core::config::{Known, parse_known};

/// The cases that need the projects of `acme`, and run in the tests of the
/// command.
const WITH_PROJECTS: [&str; 8] = [
    "folder-holds-no-project",
    "task-removed-not-there",
    "unknown-key-in-project-deploy",
    "needs-unknown-project",
    "without-not-a-link",
    "needs-cycle",
    "project-matches-no-project",
    "urepo-toml-below-root",
];

/// The names of the extensions that ship with urepo, and of the tools that
/// it knows.
fn known() -> Known {
    let names = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect();
    Known {
        languages: names(&["rust", "python", "js"]),
        deploys: names(&["railway", "wrangler", "pulumi"]),
        tools: names(&[
            "python",
            "node",
            "uv",
            "pnpm",
            "bun",
            "pulumi",
            "railway",
            "cargo-nextest",
        ]),
    }
}

fn folder() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/file_errors")
}

/// Checks that `cases/<name>.toml` gives the error of `cases/<name>.txt`.
fn case(name: &str) {
    let cases = folder().join("cases");
    let text = fs::read_to_string(cases.join(format!("{name}.toml"))).expect("the input is there");
    let wanted = fs::read_to_string(cases.join(format!("{name}.txt"))).expect("the error is there");
    match parse_known(&text, &known()) {
        Ok(_) => panic!("{name}.toml loads, and it must give:\n{wanted}"),
        Err(error) => assert_eq!(format!("{error}\n"), wanted, "{name}.toml"),
    }
}

#[test]
fn the_file_of_acme_loads() {
    let text = include_str!("../../../../examples/acme/urepo.toml");
    let config = parse_known(text, &known()).expect("the file of acme loads");
    assert_eq!(config.name, "acme");
}

#[test]
fn a_file_with_every_key_of_the_design_loads() {
    let text = fs::read_to_string(folder().join("every-key.toml")).expect("the file is there");
    let config = parse_known(&text, &known())
        .unwrap_or_else(|error| panic!("every-key.toml does not load:\n{error}"));
    assert_eq!(config.environments[2].approve, ["mara"]);
    assert_eq!(config.sources["hello"].programs, ["hello"]);
    assert_eq!(
        config.sources["hello"].targets["macos-aarch64"],
        "aarch64-apple-darwin"
    );
    assert_eq!(
        config.cache.as_ref().map(|cache| cache.bucket.as_str()),
        Some("s3://acme-cache")
    );
    assert_eq!(config.languages["go"].detect.as_deref(), Some("go.mod"));
    assert_eq!(config.deploys["fly"].keep, ["dist"]);
    let a = &config.projects["a"];
    assert_eq!(a.deploy.as_ref().unwrap().commands.keep, ["a/dist"]);
    assert_eq!(a.services.as_ref().unwrap().ports, ["a", "db"]);
    assert_eq!(a.tools[0].version, "3.13.2");
    let test = &a.tasks["test"];
    assert_eq!(
        (
            test.shards,
            test.retries,
            test.services,
            test.runner.as_deref()
        ),
        (Some(2), Some(1), Some(true), Some("ubuntu-24.04-arm"))
    );
    assert_eq!(a.removed, ["lint"]);
    assert_eq!(config.projects["c"].folder.as_deref(), Some("apps/site"));
    let b = config.projects["b"].deploy.as_ref().unwrap();
    assert_eq!(b.settings["service"], "acme-api");
}

#[test]
fn every_case_has_a_test() {
    let source = include_str!("main.rs");
    for entry in fs::read_dir(folder().join("cases")).expect("the cases are there") {
        let name = entry.expect("an entry reads").file_name();
        let name = name.to_string_lossy();
        let Some(stem) = name.strip_suffix(".toml") else {
            continue;
        };
        assert!(
            folder().join("cases").join(format!("{stem}.txt")).is_file(),
            "{stem}.toml has no error"
        );
        assert!(
            WITH_PROJECTS.contains(&stem) || source.contains(&format!("case(\"{stem}\")")),
            "{stem}.toml has no test"
        );
    }
}

#[test]
fn after_cycle() {
    case("after-cycle");
}

#[test]
fn check_task_twice() {
    case("check-task-twice");
}

#[test]
fn deploy_extension_unknown() {
    case("deploy-extension-unknown");
}

#[test]
fn environment_not_listed() {
    case("environment-not-listed");
}

#[test]
fn environment_twice() {
    case("environment-twice");
}

#[test]
fn lang_unknown() {
    case("lang-unknown");
}

#[test]
fn missing_name() {
    case("missing-name");
}

#[test]
fn old_ambient() {
    case("old-ambient");
}

#[test]
fn old_apply() {
    case("old-apply");
}

#[test]
fn old_cache_false() {
    case("old-cache-false");
}

#[test]
fn old_depends() {
    case("old-depends");
}

#[test]
fn old_local() {
    case("old-local");
}

#[test]
fn old_pass() {
    case("old-pass");
}

#[test]
fn old_release() {
    case("old-release");
}

#[test]
fn old_store() {
    case("old-store");
}

#[test]
fn old_workspace() {
    case("old-workspace");
}

#[test]
fn unknown_key_in_cache() {
    case("unknown-key-in-cache");
}

#[test]
fn unknown_key_in_check() {
    case("unknown-key-in-check");
}

#[test]
fn unknown_key_in_deploy() {
    case("unknown-key-in-deploy");
}

#[test]
fn unknown_key_in_environment() {
    case("unknown-key-in-environment");
}

#[test]
fn unknown_key_in_lang() {
    case("unknown-key-in-lang");
}

#[test]
fn unknown_key_in_project() {
    case("unknown-key-in-project");
}

#[test]
fn unknown_key_in_project_services() {
    case("unknown-key-in-project-services");
}

#[test]
fn unknown_key_in_task() {
    case("unknown-key-in-task");
}

#[test]
fn unknown_key_in_tool() {
    case("unknown-key-in-tool");
}

#[test]
fn unknown_tool() {
    case("unknown-tool");
}

#[test]
fn unknown_top_level_key() {
    case("unknown-top-level-key");
}

#[test]
fn wrong_type_boolean() {
    case("wrong-type-boolean");
}

#[test]
fn wrong_type_command() {
    case("wrong-type-command");
}

#[test]
fn wrong_type_deploy() {
    case("wrong-type-deploy");
}

#[test]
fn wrong_type_list_of_strings() {
    case("wrong-type-list-of-strings");
}

#[test]
fn wrong_type_string() {
    case("wrong-type-string");
}

#[test]
fn wrong_type_table() {
    case("wrong-type-table");
}

#[test]
fn wrong_type_task() {
    case("wrong-type-task");
}

#[test]
fn wrong_type_tool_version() {
    case("wrong-type-tool-version");
}

#[test]
fn wrong_type_variable() {
    case("wrong-type-variable");
}

#[test]
fn wrong_type_whole_number() {
    case("wrong-type-whole-number");
}

#[test]
fn env_and_secret() {
    case("env-and-secret");
}

#[test]
fn folder_outside() {
    case("folder-outside");
}

#[test]
fn inputs_pattern() {
    case("inputs-pattern");
}

#[test]
fn task_true() {
    case("task-true");
}
