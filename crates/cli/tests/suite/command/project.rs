//! `urepo project list` and `urepo project show`.

use crate::support::workspace::{Workspace, cargo_workspace, explicit_workspace};

#[test]
fn project_list_names_every_explicit_project() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["project", "list"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    for expected in [
        "core",
        "docs",
        "web",
        "packages/core",
        "apps/web",
        "explicit",
    ] {
        assert!(
            run.stdout.contains(expected),
            "{expected} in {}",
            run.stdout
        );
    }
}

#[test]
fn project_list_json_is_the_view() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["project", "list", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["v"], 1);
    let names: Vec<&str> = document["projects"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|project| project["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(names, ["core", "docs", "web"]);
    assert_eq!(document["projects"][2]["path"], "apps/web");
    assert_eq!(document["projects"][2]["origin"], "explicit");
}

#[test]
fn project_show_lists_the_dependencies_and_the_tools_of_the_project() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["project", "show", "web"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(
        run.stdout.contains("depends       core, docs"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("22.4.0"), "{}", run.stdout);
    assert!(run.stdout.contains("Build the site"), "{}", run.stdout);
}

#[test]
fn project_show_json_carries_the_dependents() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["project", "show", "core", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["dependents"], serde_json::json!(["web"]));
}

#[test]
fn project_show_of_an_unknown_project_exits_2() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["project", "show", "missing"]);
    assert_eq!(run.status, 2);
    assert!(run.stderr.contains("missing"), "{}", run.stderr);
}

#[test]
fn project_list_without_a_workspace_exits_2() {
    let run = Workspace::new().urepo(&["project", "list"]);
    assert_eq!(run.status, 2);
}

#[test]
fn the_cargo_extension_finds_the_crates_and_their_edge() {
    let Some(workspace) = cargo_workspace() else {
        return;
    };
    workspace.urepo(&["config", "init"]);
    let run = workspace.urepo(&["project", "show", "crates/app", "--json"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["extensions"], serde_json::json!(["cargo"]));
    assert_eq!(document["dependencies"], serde_json::json!(["crates/base"]));
}

/// The explicit workspace with a workspace of its own in
/// `examples/tally`, which holds the project `app`.
fn nesting_workspace() -> Workspace {
    let workspace = explicit_workspace();
    workspace.write(
        "examples/tally/.urepo/urepo.toml",
        "[workspace]\nname = \"tally\"\nurepo = \"0.1.0\"\nextensions = []\n",
    );
    workspace.write(
        "examples/tally/app/urepo.toml",
        "[project]\nname = \"app\"\n\n[task.build]\nrun = \"echo app\"\n",
    );
    workspace
}

#[test]
fn a_nested_workspace_is_not_part_of_the_outer_one() {
    let workspace = nesting_workspace();
    let run = workspace.urepo(&["project", "list", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let names: Vec<&str> = document["projects"]
        .as_array()
        .expect("a list of projects")
        .iter()
        .filter_map(|project| project["name"].as_str())
        .collect();
    assert_eq!(names, ["core", "docs", "web"]);
}

#[test]
fn inside_a_nested_workspace_urepo_uses_that_workspace() {
    let workspace = nesting_workspace();
    let run = workspace.urepo_in(
        &workspace.path().join("examples/tally/app"),
        &["project", "list", "--json"],
    );
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["projects"][0]["name"], "app", "{document}");
    assert_eq!(document["projects"].as_array().map(Vec::len), Some(1));
}
