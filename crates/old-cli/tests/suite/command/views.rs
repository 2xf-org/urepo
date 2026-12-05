//! `urepo` with no command: its help, and status 0.

use crate::support::workspace::running_workspace;

#[test]
fn urepo_with_no_arguments_prints_the_help_and_exits_0() {
    let workspace = running_workspace();
    let run = workspace.urepo(&[]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("Usage: urepo"), "{}", run.stdout);
    assert!(run.stdout.contains("task "), "{}", run.stdout);
    assert_eq!(run.stderr, "");
}
