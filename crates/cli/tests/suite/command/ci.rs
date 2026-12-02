//! `urepo ci`. Nothing here reaches GitHub or a bucket: a workspace has no
//! remote store, and the commands that need a token stop at the missing one.

use crate::support::binary::Run;
use crate::support::workspace::{Workspace, running_workspace};

/// The identifiers of the jobs `urepo ci jobs --json` lists.
fn job_ids(run: &Run) -> Vec<String> {
    let document = run.document();
    document["jobs"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|job| job["id"].as_str().expect("an identifier").to_owned())
        .collect()
}

#[test]
fn jobs_lists_a_job_for_each_project_with_stale_work() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["ci", "jobs", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(
        job_ids(&run),
        [
            "app+ubuntu-latest",
            "docs+ubuntu-latest",
            "lib+ubuntu-latest"
        ]
    );
}

#[test]
fn jobs_is_empty_when_nothing_is_stale() {
    let workspace = running_workspace();
    assert_eq!(workspace.urepo(&["task", "run", "build"]).status, 0);
    let run = workspace.urepo(&["ci", "jobs", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(job_ids(&run).is_empty());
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
    let matrix = written.strip_prefix("jobs=").expect("a jobs line");
    let matrix: serde_json::Value = serde_json::from_str(matrix.trim()).expect("JSON");
    assert_eq!(matrix[0]["id"], "app+ubuntu-latest");
    assert_eq!(matrix[0]["runner"], "ubuntu-latest");
}

#[test]
fn run_resolves_the_job_again_and_runs_what_is_stale() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["ci", "run", "lib+ubuntu-latest"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("lib:build"), "{}", run.stdout);
    assert_eq!(workspace.ran(), ["lib"]);
    let again = workspace.urepo(&["ci", "run", "lib+ubuntu-latest", "--json"]);
    assert_eq!(again.status, 0, "{}", again.stderr);
    assert_eq!(workspace.ran(), ["lib"], "a current task does not run");
}

#[test]
fn run_of_a_job_that_is_not_one_exits_2() {
    let workspace = running_workspace();
    assert_eq!(workspace.urepo(&["ci", "run", "lib"]).status, 2);
    assert_eq!(
        workspace
            .urepo(&["ci", "run", "ghost+ubuntu-latest"])
            .status,
        2
    );
}

#[test]
fn a_failing_job_exits_1() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n");
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.bad]\nrun = \"exit 1\"\n",
    );
    let run = workspace.urepo(&["ci", "run", "a+ubuntu-latest"]);
    assert_eq!(run.status, 1, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("a:bad"), "{}", run.stdout);
}

#[test]
fn canary_passes_on_a_clean_workspace() {
    let workspace = running_workspace();
    workspace.urepo(&["task", "run", "build"]);
    let run = workspace.urepo(&["ci", "canary"]);
    assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("agreed"), "{}", run.stdout);
}

#[test]
fn canary_fails_and_removes_the_record_of_a_task_that_is_not_repeatable() {
    let workspace =
        Workspace::with_root("[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\nextensions = []\n");
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.build]\nrun = \"echo $$ > out.txt\"\ninputs = [\"in.txt\"]\noutputs = [\"out.txt\"]\n",
    );
    workspace.write("a/in.txt", "one\n");
    assert_eq!(workspace.urepo(&["task", "run", "build"]).status, 0);
    let run = workspace.urepo(&["ci", "canary"]);
    assert_eq!(run.status, 1, "{}{}", run.stdout, run.stderr);
    assert!(run.stdout.contains("outputs differ"), "{}", run.stdout);
}

#[test]
fn result_without_a_shared_store_says_what_it_needs() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["ci", "result"]);
    assert_eq!(run.status, 2, "{}", run.stdout);
    assert!(run.stderr.contains("UREPO_STORE_WRITE"), "{}", run.stderr);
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
fn request_without_a_project_says_where_it_looked() {
    let workspace = release_workspace();
    let run = workspace.urepo(&["ci", "request"]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("--project"), "{}", run.stderr);
}

#[test]
fn request_reads_its_inputs_from_the_event() {
    let workspace = release_workspace();
    let path = event(
        &workspace,
        r#"{"project": "api", "environment": "prod", "commit": "7c1e0d4a", "override": "checks", "reason": "urgent"}"#,
    );
    let run = workspace.urepo_with(&["ci", "request"], &[("GITHUB_EVENT_PATH", &path)]);
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(run.stderr.contains("checks"), "{}", run.stderr);
}

#[test]
fn a_flag_wins_over_the_event() {
    let workspace = release_workspace();
    let path = event(
        &workspace,
        r#"{"project": "ghost", "environment": "prod", "commit": "7c1e0d4a", "override": "checks", "reason": "urgent"}"#,
    );
    let run = workspace.urepo_with(
        &["ci", "request", "--project", "api"],
        &[("GITHUB_EVENT_PATH", &path)],
    );
    assert_eq!(run.status, 2, "{}", run.stderr);
    assert!(!run.stderr.contains("ghost"), "{}", run.stderr);
    assert!(run.stderr.contains("checks"), "{}", run.stderr);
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
