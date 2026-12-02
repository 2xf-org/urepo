//! The views that read the tally example, as text and as JSON.

use crate::support::example::Example;

#[test]
fn task_list() {
    let example = Example::new("tally");
    example.freeze("task-list", &["task", "list"]);
    example.freeze("task-list-json", &["--json", "task", "list"]);
}

#[test]
fn task_graph() {
    let example = Example::new("tally");
    example.freeze("task-graph", &["task", "graph"]);
    example.freeze("task-graph-json", &["--json", "task", "graph"]);
}

#[test]
fn config_show() {
    let example = Example::new("tally");
    example.freeze("config-show", &["config", "show"]);
    example.freeze("config-show-json", &["--json", "config", "show"]);
}

#[test]
fn config_check() {
    let example = Example::new("tally");
    example.freeze("config-check", &["config", "check"]);
    example.freeze("config-check-json", &["--json", "config", "check"]);
}

#[test]
fn project_list() {
    let example = Example::new("tally");
    example.freeze("project-list", &["project", "list"]);
    example.freeze("project-list-json", &["--json", "project", "list"]);
}

#[test]
fn project_show() {
    let example = Example::new("tally");
    example.freeze("project-show-lib", &["project", "show", "lib"]);
    example.freeze(
        "project-show-lib-json",
        &["--json", "project", "show", "lib"],
    );
}

#[test]
fn tool_list() {
    let example = Example::new("tally");
    example.freeze("tool-list", &["tool", "list"]);
    example.freeze("tool-list-json", &["--json", "tool", "list"]);
}

#[test]
fn store_status_after_a_run() {
    let example = Example::new("tally");
    example.prepare(&["run", "build"]);
    example.freeze("store-status", &["store", "status"]);
    example.freeze("store-status-json", &["--json", "store", "status"]);
}
