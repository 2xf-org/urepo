//! Runs of the tally example's tasks, and what `urepo task why` says about them.

use crate::support::example::Example;

#[test]
#[ignore = "old docs replaced"]
fn the_first_run_of_the_builds_runs_them_and_the_second_finds_them_current() {
    let example = Example::new("tally");
    example.freeze_parallel("run-build-first", &["run", "build"]);
    example.freeze_parallel("run-build-second", &["run", "build"]);
}

#[test]
#[ignore = "old docs replaced"]
fn the_same_two_runs_as_json() {
    let example = Example::new("tally");
    example.freeze_parallel("run-build-first-json", &["--json", "run", "build"]);
    example.freeze_parallel("run-build-second-json", &["--json", "run", "build"]);
}

#[test]
#[ignore = "old docs replaced"]
fn a_dry_run() {
    let example = Example::new("tally");
    example.freeze("dry-run-build", &["run", "build", "--dry-run"]);
    example.freeze(
        "dry-run-build-json",
        &["--json", "run", "build", "--dry-run"],
    );
}

#[test]
#[ignore = "old docs replaced"]
fn why_after_a_run() {
    let example = Example::new("tally");
    example.prepare(&["run", "build"]);
    example.freeze("task-why-current", &["task", "why", "lib:build"]);
    example.freeze(
        "task-why-current-json",
        &["--json", "task", "why", "lib:build"],
    );
}

#[test]
#[ignore = "old docs replaced"]
fn why_after_an_edit() {
    let example = Example::new("tally");
    example.prepare(&["run", "build"]);
    let words = example.read("lib/words.txt");
    example.write("lib/words.txt", &format!("{words}total\n"));
    example.freeze("task-why-edited", &["task", "why", "lib:build"]);
    example.freeze(
        "task-why-edited-json",
        &["--json", "task", "why", "lib:build"],
    );
}

/// The tutorial's failing lint: a script that does not start with `set -eu`.
fn loose_script() -> Example {
    let example = Example::new("tally");
    example.write("scripts/loose.sh", "#!/bin/sh\necho loose\n");
    example
}

#[test]
#[ignore = "old docs replaced"]
fn a_failing_lint() {
    loose_script().freeze("run-lint-failed", &["run", "lint"]);
    loose_script().freeze("run-lint-failed-json", &["--json", "run", "lint"]);
}
