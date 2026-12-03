//! The built `urepo-import` on a real disk: its text, its JSON, and its exit
//! statuses.

use serde_json::Value;
use urepo_core::config::RootFile;

use crate::support::binary::Workspace;

/// A workspace with a root project and a `mise.toml` that has a translatable
/// task, a tool of the catalog, a variable, and a tool the catalog lacks.
fn mise_workspace() -> Workspace {
    let version = env!("CARGO_PKG_VERSION");
    let workspace = Workspace::with_root(&format!(
        "[workspace]\nname = \"site\"\nurepo = \"{version}\"\nextensions = []\n\n[project]\n"
    ));
    workspace.write(
        "mise.toml",
        "[tools]\nnode = \"22.4.0\"\nnot-a-real-tool = \"1\"\n\n[env]\nGREETING = \"hello\"\n\n[tasks.build]\nrun = \"echo build\"\ndescription = \"Build the site\"\n",
    );
    workspace
}

#[test]
fn a_dry_run_writes_nothing() {
    let workspace = mise_workspace();
    let before = workspace.read(".urepo/urepo.toml");
    let run = workspace.import(&["mise", "--dry-run"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("would be edited"), "{}", run.stdout);
    assert_eq!(workspace.read(".urepo/urepo.toml"), before);
}

#[test]
fn an_import_writes_a_root_file_that_loads_and_leaves_mise_toml_as_it_was() {
    let workspace = mise_workspace();
    let mise = workspace.read("mise.toml");
    let run = workspace.import(&["mise"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let written = workspace.read(".urepo/urepo.toml");
    assert!(written.contains("echo build"), "{written}");
    assert!(RootFile::parse(&written).is_ok(), "{written}");
    assert_eq!(workspace.read("mise.toml"), mise);
}

#[test]
fn entries_left_to_port_still_succeed_and_are_listed() {
    let workspace = mise_workspace();
    let run = workspace.import(&["mise"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let (summary, rest) = run.stdout.split_once("\n\n").expect("a summary first");
    assert!(summary.contains("translated"), "{summary}");
    assert!(summary.contains("not-a-real-tool"), "{summary}");
    assert!(rest.contains("tool not-a-real-tool"), "{rest}");
}

#[test]
fn with_json_the_view_is_one_document() {
    let workspace = mise_workspace();
    let run = workspace.import(&["--json", "mise", "--dry-run"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: Value = serde_json::from_str(&run.stdout).expect("one JSON document");
    assert_eq!(document["v"], 1);
    assert_eq!(document["dry_run"], true);
    assert_eq!(document["summary"]["tasks_translated"], 1);
}

#[test]
fn a_workspace_without_a_mise_toml_exits_2_and_with_json_says_why() {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n\n[project]\n",
    );
    let run = workspace.import(&["mise"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.starts_with("error: "), "{}", run.stderr);
    assert!(run.stderr.contains("mise.toml"), "{}", run.stderr);
    let run = workspace.import(&["mise", "--json"]);
    let document: Value = serde_json::from_str(&run.stdout).expect("one JSON document");
    assert_eq!(document["v"], 1);
    assert!(document["error"].as_str().unwrap().contains("mise.toml"));
}

#[test]
fn a_missing_source_is_refused_with_status_2() {
    let workspace = mise_workspace();
    let run = workspace.import(&[]);
    assert_eq!(run.status, 2, "{}", run.stdout);
    assert!(run.stderr.contains("mise"), "{}", run.stderr);
}
