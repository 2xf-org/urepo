//! `urepo release`. The tests never reach GitHub: they stop at the address, or at
//! the missing token.

use crate::support::binary::Run;
use crate::support::workspace::Workspace;

/// A workspace with two environments and a project with a release table.
fn release_workspace() -> Workspace {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"shop\"\nurepo = \"0.1.0\"\n\n[environment.dev]\nsource = \"main\"\nauto = true\n\n[environment.prod]\nafter = \"dev\"\n",
    );
    workspace.write(
        "api/urepo.toml",
        "[project]\nname = \"api\"\n\n[release.prod]\napply = \"true\"\n",
    );
    workspace
}

/// A `urepo` run that does not find a token for GitHub.
fn without_token(workspace: &Workspace, arguments: &[&str]) -> Run {
    workspace.urepo_with(arguments, &[("GITHUB_TOKEN", ""), ("GH_TOKEN", "")])
}

#[test]
fn list_of_an_address_without_an_environment_exits_2() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["release", "list", "api"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
}

#[test]
fn list_of_an_unknown_project_exits_2_and_names_it() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["release", "list", "ghost@prod"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("ghost"), "{}", run.stderr);
}

#[test]
fn list_of_an_environment_the_project_does_not_release_to_exits_2() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["release", "list", "api@dev"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("release.dev"), "{}", run.stderr);
}

#[test]
fn list_without_a_token_says_what_is_missing() {
    let workspace = release_workspace();
    let run = without_token(&workspace, &["release", "list", "api@prod"]);
    assert_ne!(run.status, 0, "{}", run.stdout);
    assert!(run.stderr.contains("GITHUB_TOKEN"), "{}", run.stderr);
}

#[test]
fn status_without_a_token_says_what_is_missing() {
    let workspace = release_workspace();
    let run = without_token(&workspace, &["release", "status"]);
    assert_ne!(run.status, 0, "{}", run.stdout);
    assert!(run.stderr.contains("GITHUB_TOKEN"), "{}", run.stderr);
}

#[test]
fn plan_without_a_token_says_what_is_missing() {
    let workspace = release_workspace();
    let run = without_token(&workspace, &["release", "plan", "api@prod"]);
    assert_ne!(run.status, 0, "{}", run.stdout);
    assert!(run.stderr.contains("GITHUB_TOKEN"), "{}", run.stderr);
}

#[test]
fn plan_of_an_address_without_an_environment_exits_2() {
    let workspace = release_workspace();
    assert_eq!(workspace.urepo(&["release", "plan", "api"]).status, 2);
}

#[test]
fn plan_refuses_a_commit_that_is_not_one() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["release", "plan", "api@prod", "--commit", "main"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
}

#[test]
fn request_takes_no_commit_and_waives_no_gate() {
    let workspace = release_workspace();
    for flag in ["--commit", "--override", "--reason"] {
        let run = workspace.urepo(&["release", "request", "api@prod", flag, "7c1e0d4a"]);
        assert_eq!(run.status, 2, "{}", run.stderr);
        assert!(run.stderr.contains(flag), "{}", run.stderr);
    }
}

#[test]
fn request_without_a_token_says_what_is_missing() {
    let workspace = release_workspace();
    let run = without_token(&workspace, &["release", "request", "api@prod", "--dry-run"]);
    assert_ne!(run.status, 0, "{}", run.stdout);
    assert!(
        run.stderr.contains("GITHUB_TOKEN") || run.stderr.contains("git"),
        "{}",
        run.stderr
    );
}

#[test]
fn request_for_all_of_an_environment_without_a_release_exits_2() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["release", "request", "all@dev", "--dry-run"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(
        run.stderr.contains("no project has a [release.dev] table"),
        "{}",
        run.stderr
    );
}

/// A dry run for every project reads nothing from GitHub and needs no
/// token.
#[test]
fn a_dry_run_of_a_request_for_all_prints_the_request_without_a_token() {
    let workspace = release_workspace();
    let run = without_token(
        &workspace,
        &["release", "request", "all@prod", "--dry-run", "--json"],
    );
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document = run.document();
    assert_eq!(document["request"]["project"], serde_json::Value::Null);
    assert_eq!(document["request"]["environment"], "prod");
    assert_eq!(document["name"], "release all@prod");
}
