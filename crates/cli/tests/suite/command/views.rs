//! `urepo` with no arguments where no person can answer: its help, as text
//! and with `--json`.

use serde_json::Value;

use crate::support::workspace::running_workspace;

#[test]
fn urepo_with_no_arguments_and_no_terminal_prints_the_help_and_exits_2() {
    let workspace = running_workspace();
    let run = workspace.urepo(&[]);
    assert_eq!(run.status, 2);
    assert!(run.stderr.contains("Usage: urepo"), "{}", run.stderr);
    assert!(run.stderr.contains("task "), "{}", run.stderr);
    assert_eq!(run.stdout, "");
}

#[test]
fn with_json_and_no_command_the_refusal_is_a_failure_document() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["--json"]);
    assert_eq!(run.status, 2);
    let document: Value = serde_json::from_str(&run.stdout).expect("one JSON document");
    assert_eq!(document["v"], 1);
    assert!(document["error"].as_str().unwrap().contains("Usage: urepo"));
}
