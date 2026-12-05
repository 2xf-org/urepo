//! What `urepo` refuses, and the exit status it refuses with.

use crate::support::example::Example;

#[test]
#[ignore = "old docs replaced"]
fn an_unknown_target() {
    Example::new("tally").freeze("refusal-unknown-target", &["run", "nosuch"]);
}

#[test]
#[ignore = "old docs replaced"]
fn a_malformed_root_file() {
    let example = Example::new("tally");
    let root = example.read(".urepo/urepo.toml");
    example.write(".urepo/urepo.toml", &format!("{root}\n[task.broken\n"));
    example.freeze("refusal-malformed-config", &["task", "list"]);
}

#[test]
#[ignore = "old docs replaced"]
fn a_cycle_in_after() {
    let example = Example::new("tally");
    let lib = example.read("lib/urepo.toml");
    let cycle = lib.replacen("[task.build]\n", "[task.build]\nafter = [\"test\"]\n", 1);
    assert_ne!(lib, cycle, "lib:build is declared as the cycle needs");
    example.write("lib/urepo.toml", &cycle);
    example.freeze("refusal-cycle", &["run", "build"]);
}

#[test]
#[ignore = "old docs replaced"]
fn an_unknown_flag_with_json() {
    Example::new("tally").freeze(
        "refusal-unknown-flag-json",
        &["--json", "task", "list", "--bogus"],
    );
}

#[test]
#[ignore = "old docs replaced"]
fn release_status_without_an_environment() {
    Example::new("tally").freeze("release-status-no-environment", &["release", "status"]);
}

#[test]
#[ignore = "old docs replaced"]
fn release_status_without_a_token() {
    Example::new("release").freeze("release-status-no-token", &["release", "status"]);
}
