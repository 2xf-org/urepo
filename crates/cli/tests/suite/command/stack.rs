//! `urepo stack` and `urepo up`. Docker is never started: every test that reaches
//! a stack is a dry run, or fails before one starts.

use crate::support::workspace::Workspace;

/// A workspace where `api` requires `db`, and both have a `[stack]` table.
fn stack_workspace(extensions: &str) -> Workspace {
    let workspace = Workspace::with_root(&format!(
        "[workspace]\nname = \"shop\"\nurepo = \"0.1.0\"\nextensions = {extensions}\n"
    ));
    workspace.write(
        "db/urepo.toml",
        "[project]\nname = \"db\"\n\n[stack]\nports = [\"sql\"]\n",
    );
    workspace.write(
        "api/urepo.toml",
        "[project]\nname = \"api\"\nrequires = [\"db\"]\n\n[stack]\n",
    );
    workspace
}

#[test]
fn a_dry_run_of_up_lists_the_docker_commands_of_the_stack_and_what_it_requires() {
    let workspace = stack_workspace(r#"["compose"]"#);
    let run = workspace.urepo(&["stack", "up", "api", "--dry-run"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    let would_run: Vec<&str> = run
        .stdout
        .lines()
        .filter(|line| line.contains("would run"))
        .collect();
    assert_eq!(would_run.len(), 2, "one line per stack: {}", run.stdout);
    assert!(would_run[0].starts_with("db"), "{}", run.stdout);
    let network: Vec<&str> = run
        .stdout
        .lines()
        .filter(|line| line.contains("docker network"))
        .collect();
    assert_eq!(network.len(), 1, "one line for the network: {}", run.stdout);
    assert!(
        network[0].contains("docker network inspect")
            && network[0].contains("only when it is missing"),
        "{}",
        run.stdout
    );
    assert!(
        would_run.iter().all(|line| line.contains("docker")),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("up --wait"), "{}", run.stdout);
}

#[test]
fn a_dry_run_of_up_starts_nothing_and_leases_no_ports() {
    let workspace = stack_workspace(r#"["compose"]"#);
    assert_eq!(workspace.urepo(&["up", "api", "--dry-run"]).status, 0);
    assert!(!workspace.path().join(".urepo/local/ports.toml").exists());
    assert!(!workspace.path().join(".urepo/ports").exists());
}

#[test]
fn the_shortcut_up_is_stack_up() {
    let workspace = stack_workspace(r#"["compose"]"#);
    let shortcut = workspace.urepo(&["up", "api", "--dry-run"]);
    let group = workspace.urepo(&["stack", "up", "api", "--dry-run"]);
    assert_eq!((shortcut.status, shortcut.stdout), (0, group.stdout));
}

#[test]
fn up_json_is_the_view_with_the_commands() {
    let workspace = stack_workspace(r#"["compose"]"#);
    let run = workspace.urepo(&["stack", "up", "api", "--dry-run", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["v"], 1);
    assert_eq!(document["dry_run"], true);
    assert_eq!(document["stacks"].as_array().expect("stacks").len(), 2);
}

#[test]
fn a_stack_command_without_compose_enabled_exits_2() {
    let workspace = stack_workspace("[]");
    for arguments in [
        &["stack", "up", "--dry-run"][..],
        &["stack", "down"],
        &["stack", "status"],
        &["stack", "logs", "api"],
        &["up"],
    ] {
        let run = workspace.urepo(arguments);
        assert_eq!(run.status, 2, "{arguments:?}: {}", run.stderr);
        assert!(run.stderr.contains("compose"), "{}", run.stderr);
    }
}

#[test]
fn a_dry_run_of_down_lists_the_commands_and_keeps_the_volumes() {
    let workspace = stack_workspace(r#"["compose"]"#);
    let run = workspace.urepo(&["stack", "down", "--dry-run"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("the volumes are kept"),
        "{}",
        run.stdout
    );
    assert!(!run.stdout.contains("--volumes"), "{}", run.stdout);
}

#[test]
fn a_dry_run_of_down_with_volumes_asks_nothing_and_shows_the_deletion() {
    let workspace = stack_workspace(r#"["compose"]"#);
    let run = workspace.urepo(&["stack", "down", "--volumes", "--dry-run"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(
        run.stdout.contains("the volumes would be deleted"),
        "{}",
        run.stdout
    );
    assert!(run.stdout.contains("down --volumes"), "{}", run.stdout);
}

#[test]
fn down_with_volumes_needs_a_confirmation_and_without_a_terminal_exits_2() {
    let workspace = stack_workspace(r#"["compose"]"#);
    let run = workspace.urepo(&["stack", "down", "--volumes"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("--yes"), "{}", run.stderr);
}

#[test]
fn a_dry_run_of_logs_prints_the_command_that_follows_the_stack() {
    let workspace = stack_workspace(r#"["compose"]"#);
    let run = workspace.urepo(&["stack", "logs", "api", "--dry-run"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("logs --follow"), "{}", run.stdout);
}

#[test]
fn up_of_a_project_with_no_stack_among_what_it_requires_exits_2() {
    let workspace = stack_workspace(r#"["compose"]"#);
    workspace.write("docs/urepo.toml", "[project]\nname = \"docs\"\n");
    let run = workspace.urepo(&["stack", "up", "docs", "--dry-run"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("[stack]"), "{}", run.stderr);
}
