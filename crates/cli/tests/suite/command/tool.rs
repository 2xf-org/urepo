//! `urepo install`, `urepo exec`, `urepo activate`, `urepo tool list`, `urepo tool lock` and
//! `urepo tool shell`.

use std::path::Path;

use crate::support::workspace::{Workspace, explicit_workspace};

/// A workspace of one project with no tools, where a program runs at once.
fn toolless_workspace() -> Workspace {
    let workspace = Workspace::with_root("[workspace]\nname = \"bare\"\nurepo = \"0.1.0\"\n");
    workspace.write("app/urepo.toml", "[project]\nname = \"app\"\n");
    workspace
}

#[test]
fn tool_list_marks_a_project_that_differs_from_the_root() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["tool", "list"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let web = run
        .stdout
        .lines()
        .find(|line| line.starts_with("web"))
        .expect("a row for web");
    assert!(web.contains("22.4.0") && web.ends_with("24.18.0"), "{web}");
}

#[test]
fn tool_list_json_has_the_root_and_each_project() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["tool", "list", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["root"][0]["tool"], "node");
    assert_eq!(document["projects"].as_array().expect("a list").len(), 3);
}

#[test]
fn the_moved_tool_commands_name_their_new_place() {
    let workspace = explicit_workspace();
    for (arguments, expected) in [
        (
            &["tool", "install"][..],
            "`urepo tool install` moved to `urepo install`",
        ),
        (
            &["tool", "run", "node", "-v"][..],
            "`urepo tool run` moved to `urepo exec`",
        ),
    ] {
        let run = workspace.urepo(arguments);
        assert_eq!(run.status, 2, "{}", run.stderr);
        assert!(run.stderr.contains(expected), "{}", run.stderr);
    }
}

#[test]
fn install_without_a_lock_says_to_lock_first() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["install"]);
    assert_eq!(run.status, 2, "{}", run.stdout);
    assert!(
        run.stderr.contains("run `urepo tool lock`"),
        "{}",
        run.stderr
    );
    assert!(!workspace.path().join(".urepo/urepo.lock").exists());
}

#[test]
fn a_dry_run_install_names_each_tool_and_downloads_nothing() {
    let workspace = explicit_workspace();
    workspace.pin(&[("node", "24.18.0"), ("node", "22.4.0")]);
    let run = workspace.urepo(&["install", "--dry-run", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["dry_run"], true);
    let versions: Vec<&str> = document["tools"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|tool| tool["version"].as_str().expect("a version"))
        .collect();
    assert_eq!(versions, ["22.4.0", "24.18.0"]);
    assert_eq!(document["tools"][0]["outcome"], "would_install");
    assert!(!workspace.path().join(".urepo/tools").exists());
}

#[test]
fn a_dry_run_install_prints_what_it_would_do() {
    let workspace = explicit_workspace();
    workspace.pin(&[("node", "24.18.0"), ("node", "22.4.0")]);
    let run = workspace.urepo(&["install", "--dry-run"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("would install"), "{}", run.stdout);
}

#[test]
fn a_dry_run_lock_names_each_platform_and_writes_nothing() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["tool", "lock", "--dry-run", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["dry_run"], true);
    let tools = document["tools"].as_array().expect("a list");
    assert_eq!(tools.len(), 12, "two node versions on six platforms");
    assert!(tools.iter().all(|entry| entry["outcome"] == "would_lock"));
    assert!(!workspace.path().join(".urepo/urepo.lock").exists());
    let text = workspace.urepo(&["tool", "lock", "--dry-run"]);
    assert_eq!(text.status, 0, "{}", text.stderr);
    assert!(
        text.stdout.contains("windows-aarch64  would lock"),
        "{}",
        text.stdout
    );
}

/// A lock file an older `urepo` wrote, with a BLAKE3 checksum.
const OLD_LOCK: &str = r#"v = 1

[tools.node."24.18.0".linux-x86_64]
url = "https://nodejs.org/dist/v24.18.0/node-v24.18.0-linux-x64.tar.gz"
hash = "b3:0000000000000000000000000000000000000000000000000000000000000000"
"#;

#[test]
fn lock_runs_over_a_lock_file_of_an_older_urepo_that_other_commands_refuse() {
    let workspace = explicit_workspace();
    workspace.write(".urepo/urepo.lock", OLD_LOCK);
    let refused = workspace.urepo(&["install", "--dry-run"]);
    assert_eq!(refused.status, 2, "{}", refused.stderr);
    assert!(refused.stderr.contains("urepo.lock"), "{}", refused.stderr);
    let run = workspace.urepo(&["tool", "lock", "--dry-run", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let tools = document["tools"].as_array().expect("a list");
    assert_eq!(tools.len(), 12, "two node versions on six platforms");
    assert!(tools.iter().all(|entry| entry["outcome"] == "would_lock"));
    let kept = std::fs::read_to_string(workspace.path().join(".urepo/urepo.lock")).expect("a lock");
    assert_eq!(kept, OLD_LOCK, "a dry run writes nothing");
}

#[test]
fn exec_ends_with_the_status_of_the_program() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("app"), &["exec", "--", "sh", "-c", "exit 7"]);
    assert_eq!(run.status, 7, "{}", run.stderr);
}

#[test]
fn exec_gives_the_program_the_output_of_urepo() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("app"), &["exec", "--", "echo", "hello"]);
    assert_eq!((run.status, run.stdout.as_str()), (0, "hello\n"));
}

#[test]
fn exec_starts_the_program_in_the_folder_dash_c_names() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(
        Path::new("."),
        &["-C", "app", "exec", "--", "sh", "-c", "pwd"],
    );
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.trim_end().ends_with("/app"), "{}", run.stdout);
}

#[test]
fn exec_without_a_program_exits_2() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("app"), &["exec"]);
    assert_eq!(run.status, 2);
}

#[test]
fn tool_shell_of_a_project_with_no_tools_prints_no_line() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("app"), &["tool", "shell", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let expected = if cfg!(windows) {
        "power_shell"
    } else {
        "posix"
    };
    assert_eq!(document["shell"], expected);
    assert_eq!(document["lines"], serde_json::json!([]));
}

#[test]
fn tool_shell_of_a_project_with_no_tools_prints_a_comment_that_says_so() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("app"), &["tool", "shell"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(run.stdout, "# app has no tools\n");
}

#[test]
fn tool_list_of_a_workspace_without_tools_says_so() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("app"), &["tool", "list"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(run.stdout, "the workspace names no tools\n");
}

/// Checks that `urepo tool shell` in a folder no project owns, the workspace root here, answers
/// with the root file's tools instead of failing.
#[test]
fn tool_shell_in_a_folder_no_project_owns_uses_the_root_tools() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("."), &["tool", "shell"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("has no tools"), "{}", run.stdout);
}

#[test]
fn tool_shell_takes_the_name_of_the_shell() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(
        Path::new("app"),
        &["tool", "shell", "--shell", "fish", "--json"],
    );
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["shell"], "fish");
}

#[test]
fn tool_shell_of_a_tool_that_is_not_installed_says_which() {
    let workspace = explicit_workspace();
    let run = workspace.urepo_in(Path::new("apps/web"), &["tool", "shell"]);
    assert_ne!(run.status, 0);
    assert!(run.stderr.contains("node"), "{}", run.stderr);
}

/// `urepo x` is `urepo exec`, and takes the program's own flags without `--`.
#[test]
fn x_runs_a_program_with_its_flags_and_no_double_dash() {
    let workspace = toolless_workspace();
    let run = workspace.urepo_in(Path::new("app"), &["x", "sh", "-c", "echo hello"]);
    assert_eq!((run.status, run.stdout.as_str()), (0, "hello\n"));
}

/// The hook needs no workspace, so a shell's profile can evaluate it anywhere.
#[test]
fn activate_prints_a_hook_outside_any_workspace() {
    let workspace = Workspace::new();
    let run = workspace.urepo(&["activate", "zsh"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(
        run.stdout.contains("add-zsh-hook precmd _urepo_hook"),
        "{}",
        run.stdout
    );
}
