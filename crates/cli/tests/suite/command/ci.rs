//! `urepo ci`. Nothing here reaches GitHub or a bucket: a workspace has no
//! remote store, and the commands that need a token stop at the missing one.

use crate::support::binary::Run;
use crate::support::workspace::{Workspace, running_workspace};

/// The runner labels `urepo ci jobs --json` lists.
fn runners(run: &Run) -> Vec<String> {
    let document = run.document();
    document["jobs"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|job| job["runner"].as_str().expect("a runner label").to_owned())
        .collect()
}

#[test]
fn jobs_lists_each_runner_label_with_stale_work() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["ci", "jobs", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(runners(&run), ["ubuntu-latest"]);
}

/// A task keyed alike on every platform, so that what this machine ran is
/// what the runner would.
#[test]
fn jobs_is_empty_when_nothing_is_stale() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n");
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.build]\nrun = \"echo built > out.txt\"\noutputs = [\"out.txt\"]\nplatform = \"any\"\n",
    );
    assert_eq!(workspace.urepo(&["task", "run", "build"]).status, 0);
    let run = workspace.urepo(&["ci", "jobs", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(runners(&run).is_empty());
    let text = workspace.urepo(&["ci", "jobs"]);
    assert_eq!(text.stdout.trim(), "no job has stale work");
}

#[test]
fn jobs_writes_the_matrix_to_github_output_when_it_is_set() {
    let workspace = running_workspace();
    let output = workspace.path().join("github-output");
    let run = workspace.urepo_with(
        &["ci", "jobs", "--json"],
        &[("GITHUB_OUTPUT", output.to_str().expect("a path"))],
    );
    assert_eq!(run.status, 0, "{}", run.stderr);
    let written = std::fs::read_to_string(&output).expect("the output file");
    assert_eq!(written, "runners=[\"ubuntu-latest\"]\n");
}

#[test]
fn run_resolves_again_and_runs_what_is_stale() {
    let workspace = running_workspace();
    let summary = workspace.path().join("step-summary");
    let run = workspace.urepo_with(
        &["ci", "run", "ubuntu-latest"],
        &[("GITHUB_STEP_SUMMARY", summary.to_str().expect("a path"))],
    );
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("lib:build"), "{}", run.stdout);
    let written = std::fs::read_to_string(&summary).expect("the summary file");
    assert!(written.starts_with("### ubuntu-latest\n"), "{written}");
    let ran = workspace.ran();
    let again = workspace.urepo(&["ci", "run", "ubuntu-latest", "--json"]);
    assert_eq!(again.status, 0, "{}", again.stderr);
    assert_eq!(workspace.ran(), ran, "a current task does not run");
}

#[test]
fn run_of_a_runner_no_task_runs_on_exits_2() {
    let workspace = running_workspace();
    assert_eq!(workspace.urepo(&["ci", "run", "macos-latest"]).status, 2);
}

#[test]
fn a_failing_job_exits_1() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n");
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.bad]\nrun = \"exit 1\"\n",
    );
    let run = workspace.urepo(&["ci", "run", "ubuntu-latest"]);
    assert_eq!(run.status, 1, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("a:bad"), "{}", run.stdout);
}

/// A workspace with an environment chain and a project with release tables.
fn release_workspace() -> Workspace {
    let workspace = Workspace::with_root(
        "[workspace]\nname = \"shop\"\nurepo = \"0.1.0\"\nextensions = []\n\n[environment.dev]\nsource = \"main\"\nauto = true\n\n[environment.prod]\nafter = \"dev\"\n",
    );
    workspace.write(
        "api/urepo.toml",
        "[project]\nname = \"api\"\n\n[release.dev]\napply = \"true\"\n\n[release.prod]\napply = \"true\"\n",
    );
    workspace
}

#[test]
fn apply_list_without_a_token_says_what_is_missing() {
    let workspace = release_workspace();
    let run = workspace.urepo_with(
        &["ci", "apply", "--list"],
        &[("GITHUB_TOKEN", ""), ("GH_TOKEN", "")],
    );
    assert_ne!(run.status, 0, "{}", run.stdout);
    assert!(run.stderr.contains("GITHUB_TOKEN"), "{}", run.stderr);
}

#[test]
fn apply_needs_a_release_or_list() {
    let workspace = release_workspace();
    assert_eq!(workspace.urepo(&["ci", "apply"]).status, 2);
    assert_eq!(
        workspace
            .urepo(&["ci", "apply", "api@prod", "--list"])
            .status,
        2
    );
}

#[test]
fn apply_of_an_unknown_release_exits_2() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["ci", "apply", "ghost@prod"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("ghost"), "{}", run.stderr);
}

/// Writes the event of a `workflow_dispatch` with these inputs and returns
/// the variables that point `urepo` at it.
fn event(workspace: &Workspace, inputs: &str) -> String {
    let path = workspace.write(
        "event.json",
        &format!("{{\"inputs\": {inputs}, \"sender\": {{\"login\": \"felipe\"}}}}"),
    );
    path.to_str().expect("a path").to_owned()
}

#[test]
fn request_without_an_event_says_where_it_runs() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["ci", "request"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("release workflow"), "{}", run.stderr);
}

#[test]
fn request_reads_its_inputs_from_the_event() {
    let workspace = release_workspace();
    let path = event(
        &workspace,
        r#"{"action": "request", "project": "api", "environment": "prod", "commit": "7c1e0d4a", "override": "checks", "reason": "urgent"}"#,
    );
    let run = workspace.urepo_with(
        &["ci", "request"],
        &[("GITHUB_EVENT_PATH", &path), ("GITHUB_RUN_ID", "41")],
    );
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("checks"), "{}", run.stderr);
}

#[test]
fn request_needs_the_run_that_vouches_for_it() {
    let workspace = release_workspace();
    let path = event(
        &workspace,
        r#"{"action": "request", "project": "api", "environment": "prod", "commit": "7c1e0d4a"}"#,
    );
    let run = workspace.urepo_with(&["ci", "request"], &[("GITHUB_EVENT_PATH", &path)]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("GITHUB_RUN_ID"), "{}", run.stderr);
}

#[test]
fn an_event_that_is_not_json_exits_2() {
    let workspace = release_workspace();
    let path = workspace.write("event.json", "not json");
    let run = workspace.urepo_with(
        &["ci", "request"],
        &[("GITHUB_EVENT_PATH", path.to_str().expect("a path"))],
    );
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("not JSON"), "{}", run.stderr);
}
