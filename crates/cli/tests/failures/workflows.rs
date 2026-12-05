//! The scripts of the workflows that `urepo init` writes, run with what the
//! real `urepo` prints, so that the two cannot drift apart. They belong to
//! the integrator.

use saphyr::{LoadableYamlNode, Yaml};
use serde_json::Value;

use super::*;

/// The step with the id or the name `step` of the job `job` of the workflow
/// `file` that `urepo init` writes in `repo`, as GitHub reads it.
fn written_step(repo: &Repo, file: &str, job: &str, step: &str) -> Value {
    passes(&repo.urepo(&["init"]));
    let text = repo.read(file);
    let documents = Yaml::load_from_str(&text).expect("the workflow is YAML");
    let workflow = checks::json_of(&documents[0]);
    workflow["jobs"][job]["steps"]
        .as_array()
        .expect("a job has steps")
        .iter()
        .find(|found| found["id"] == step || found["name"] == step)
        .unwrap_or_else(|| panic!("{job} has no step {step}"))
        .clone()
}

/// What a step printed, and what it wrote to `GITHUB_OUTPUT`.
struct Ran {
    passed: bool,
    out: String,
    err: String,
    outputs: String,
}

/// Runs the script of `step` as a runner does, with `variables` in place of
/// those of the step, and a `urepo` that prints what the real `urepo`
/// printed for each command line of `answers`.
fn run_script(step: &Value, variables: &[(&str, &str)], answers: &[(String, Run)]) -> Ran {
    let folder = tempfile::tempdir().expect("a temporary folder opens");
    let bin = folder.path().join("bin");
    fs::create_dir_all(&bin).expect("a folder is made");
    let mut cases = String::new();
    for (index, (words, run)) in answers.iter().enumerate() {
        let out = folder.path().join(format!("answer-{index}"));
        fs::write(&out, &run.out).expect("a file is written");
        cases.push_str(&format!(
            "  '{words}') cat '{}'; exit {} ;;\n",
            out.display(),
            run.status
        ));
    }
    let urepo = bin.join("urepo");
    fs::write(
        &urepo,
        format!("#!/bin/bash\ncase \"$*\" in\n{cases}  *) echo \"no answer for $*\" >&2; exit 3 ;;\nesac\n"),
    )
    .expect("a file is written");
    Command::new("chmod")
        .arg("+x")
        .arg(&urepo)
        .status()
        .expect("chmod runs");
    let outputs = folder.path().join("outputs");
    let mut command = Command::new("bash");
    command
        .args(["--noprofile", "--norc", "-eo", "pipefail", "-c"])
        .arg(step["run"].as_str().expect("the step runs a script"))
        .current_dir(folder.path())
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("GITHUB_OUTPUT", &outputs);
    for (name, value) in variables {
        command.env(name, value);
    }
    let finished = command.output().expect("bash runs");
    Ran {
        passed: finished.status.success(),
        out: String::from_utf8_lossy(&finished.stdout).into_owned(),
        err: String::from_utf8_lossy(&finished.stderr).into_owned(),
        outputs: fs::read_to_string(outputs).unwrap_or_default(),
    }
}

/// The JSON of the output `name` that a step wrote.
fn output(outputs: &str, name: &str) -> Value {
    let line = outputs
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no output {name} in {outputs}"));
    serde_json::from_str(line).expect("the output is JSON")
}

/// The deploy step reads each shape that `urepo deploy --json` prints in a
/// deploy job: one deploy, `all@`, and a refusal. It shows each deploy,
/// passes on what went to the next job, and fails when one did not go.
#[test]
fn the_deploy_step_reads_what_urepo_deploy_prints() {
    let repo = c_in_dev();
    let step = written_step(&repo, ".github/workflows/deploy.yml", "deploy-qa", "deploy");
    let main = repo.head();
    let short = "3e1f0c2";
    let all = repo.urepo_with(&["deploy", "all@qa", "--json"], &DEPLOY_JOB);
    passes(&all);
    let refused = repo.urepo_with(
        &["deploy", "e@qa", "--commit", &main, "--json"],
        &DEPLOY_JOB,
    );
    assert_ne!(refused.status, 0);
    assert!(refused.err.is_empty(), "{}", refused.err);
    passes(&repo.urepo(&["deploy", "c@prod"]));
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    let one = repo.urepo_with(
        &["deploy", "c@prod", "--commit", &commit, "--json"],
        &DEPLOY_JOB,
    );
    passes(&one);
    let answers = [
        ("deploy all@qa --json".to_owned(), all),
        (format!("deploy e@qa --commit {main} --json"), refused),
        (format!("deploy c@qa --commit {commit} --json"), one),
    ];
    let requested = run_script(
        &step,
        &[("REQUESTED", "true"), ("PROJECT", "all")],
        &answers,
    );
    assert!(requested.passed, "{}", requested.err);
    assert_eq!(requested.out, format!("c@qa deployed {short}\n"));
    assert_eq!(
        output(&requested.outputs, "deployed"),
        json!([{"project": "c", "commit": short}])
    );
    let before = format!(
        r#"[{{"project": "e", "commit": "{main}"}}, {{"project": "c", "commit": "{commit}"}}]"#
    );
    let after = run_script(
        &step,
        &[("REQUESTED", "false"), ("BEFORE", &before)],
        &answers,
    );
    assert!(!after.passed, "a refusal fails the job");
    assert!(after.err.contains("e is not a project"), "{}", after.err);
    assert!(after.err.contains("  fix: "), "{}", after.err);
    assert_eq!(
        output(&after.outputs, "deployed"),
        json!([{"project": "c", "commit": short}])
    );
}

/// The plan step reads what `urepo run --dry-run --json` and `urepo list
/// --json` print, and starts one job for the workspace that has work.
#[test]
fn the_plan_step_reads_what_urepo_run_prints() {
    let repo = c_in_dev();
    let step = written_step(&repo, ".github/workflows/check.yml", "plan", "plan");
    let plan = repo.check_job(&["run", "--dry-run", "--json"]);
    let list = repo.urepo(&["list", "--json"]);
    passes(&list);
    let answers = [
        ("run --dry-run --json".to_owned(), plan),
        ("list --json".to_owned(), list),
    ];
    let variables: Vec<(String, String)> = step["env"]
        .as_object()
        .expect("the step has variables")
        .iter()
        .map(|(name, value)| (name.clone(), value.as_str().unwrap_or_default().to_owned()))
        .collect();
    let variables: Vec<(&str, &str)> = variables
        .iter()
        .map(|(name, value)| (name.as_str(), value.as_str()))
        .collect();
    let ran = run_script(&step, &variables, &answers);
    assert!(ran.passed, "{}", ran.err);
    assert_eq!(output(&ran.outputs, "failed"), json!([]));
    assert_eq!(
        output(&ran.outputs, "projects"),
        json!(["a", "b", "c", "d"])
    );
    let jobs = output(&ran.outputs, "jobs");
    let jobs = jobs.as_array().expect("the jobs are a list");
    assert!(!jobs.is_empty(), "the change to c has work");
    for job in jobs {
        assert!(job["job"].is_string() && job["tasks"].is_string(), "{job}");
    }
}
