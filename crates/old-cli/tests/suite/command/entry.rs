//! The argument tree and the exit status of a command that cannot run.

use crate::support::workspace::{CLOUD_ROOT, Workspace};

#[test]
fn an_unknown_command_exits_2() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["frobnicate"]);
    assert_eq!(run.status, 2);
    assert!(run.stderr.contains("frobnicate"), "{}", run.stderr);
}

#[test]
fn an_unknown_action_of_a_group_exits_2() {
    let workspace = Workspace::new();
    assert_eq!(workspace.urepo(&["config", "frobnicate"]).status, 2);
}

#[test]
fn help_exits_0_and_lists_the_flags_that_work_everywhere() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["--help"]);
    assert_eq!(run.status, 0);
    for flag in ["--json", "-C"] {
        assert!(run.stdout.contains(flag), "{flag} in {}", run.stdout);
    }
    for flag in ["--dry-run", "--yes", "--quiet"] {
        assert!(!run.stdout.contains(flag), "{flag} in {}", run.stdout);
    }
}

#[test]
fn a_flag_that_works_everywhere_works_after_the_action() {
    let workspace = Workspace::with_root(CLOUD_ROOT);
    let run = workspace.urepo(&["config", "show", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
}

#[test]
fn dry_run_and_yes_belong_to_the_commands_that_use_them() {
    let workspace = Workspace::with_root(CLOUD_ROOT);
    assert_eq!(workspace.urepo(&["config", "show", "--dry-run"]).status, 2);
    assert_eq!(workspace.urepo(&["config", "show", "--yes"]).status, 2);
    let help = workspace.urepo(&["task", "run", "--help"]);
    assert!(help.stdout.contains("--dry-run"), "{}", help.stdout);
    assert!(help.stdout.contains("--yes"), "{}", help.stdout);
}

#[test]
fn with_json_a_failure_is_also_one_document_on_standard_output() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["config", "show", "--json"]);
    assert_eq!(run.status, 2);
    let document = run.document();
    assert_eq!(document["v"], 1);
    let error = document["error"].as_str().expect("the error as text");
    assert!(error.contains("no .urepo/urepo.toml"), "{error}");
    assert_eq!(run.stderr, format!("error: {error}\n"));
}

#[test]
fn shortcuts_reach_their_target_commands() {
    let workspace = Workspace::with_root(CLOUD_ROOT);
    let run = workspace.urepo(&["run", "build"]);
    assert_eq!(run.status, 2);
    assert!(run.stderr.contains("no project"), "{}", run.stderr);
    let up = workspace.urepo(&["up", "--dry-run"]);
    assert_eq!(up.status, 2);
    assert!(up.stderr.contains("no project"), "{}", up.stderr);
}

#[test]
fn with_json_a_rejected_argument_is_also_one_document_on_standard_output() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["frobnicate", "--json"]);
    assert_eq!(run.status, 2);
    let document = run.document();
    assert_eq!(document["v"], 1);
    let error = document["error"].as_str().expect("the error as text");
    assert!(error.contains("frobnicate"), "{error}");
    assert!(run.stderr.contains("frobnicate"), "{}", run.stderr);
}

#[test]
fn without_json_a_rejected_argument_prints_nothing_on_standard_output() {
    let workspace = Workspace::new();
    assert_eq!(workspace.urepo(&["frobnicate"]).stdout, "");
}
