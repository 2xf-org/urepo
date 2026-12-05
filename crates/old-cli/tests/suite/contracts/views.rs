//! The views that read the tally example, as text and as JSON.

use crate::support::example::Example;

#[test]
#[ignore = "old docs replaced"]
fn task_list() {
    let example = Example::new("tally");
    example.freeze("task-list", &["task", "list"]);
    example.freeze("task-list-json", &["--json", "task", "list"]);
}

#[test]
#[ignore = "old docs replaced"]
fn config_show() {
    let example = Example::new("tally");
    example.freeze("config-show", &["config", "show"]);
    example.freeze("config-show-json", &["--json", "config", "show"]);
}

#[test]
#[ignore = "old docs replaced"]
fn config_check() {
    let example = Example::new("tally");
    example.freeze("config-check", &["config", "check"]);
    example.freeze("config-check-json", &["--json", "config", "check"]);
}

#[test]
#[ignore = "old docs replaced"]
fn project_list() {
    let example = Example::new("tally");
    example.freeze("project-list", &["project", "list"]);
    example.freeze("project-list-json", &["--json", "project", "list"]);
}

#[test]
#[ignore = "old docs replaced"]
fn project_show() {
    let example = Example::new("tally");
    example.freeze("project-show-lib", &["project", "show", "lib"]);
    example.freeze(
        "project-show-lib-json",
        &["--json", "project", "show", "lib"],
    );
}

#[test]
#[ignore = "old docs replaced"]
fn tool_list() {
    let example = Example::new("tally");
    example.freeze("tool-list", &["tool", "list"]);
    example.freeze("tool-list-json", &["--json", "tool", "list"]);
}

#[test]
#[ignore = "old docs replaced"]
fn store_status_after_a_run() {
    let example = Example::new("tally");
    example.prepare(&["run", "build"]);
    example.freeze("store-status", &["store", "status"]);
    example.freeze("store-status-json", &["--json", "store", "status"]);
}
