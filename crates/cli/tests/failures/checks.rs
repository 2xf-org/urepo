//! The failure cases of the check workflow. They belong to track C.
//!
//! Each test reads the workflow that `urepo init` writes as GitHub reads
//! it, as YAML, and runs the script of the job `result` as a runner does.

use saphyr::{LoadableYamlNode, Scalar, Yaml};
use serde_json::Value;

use super::*;

/// The check workflow that `urepo init` writes, after a first commit, read
/// as GitHub reads it.
fn check_workflow() -> Value {
    let mut repo = Repo::acme();
    passes(&repo.urepo(&["init"]));
    repo.commit("5b0e1a9");
    let text = repo.read(".github/workflows/check.yml");
    let documents = Yaml::load_from_str(&text).expect("the workflow is YAML");
    json_of(&documents[0])
}

pub(super) fn json_of(node: &Yaml<'_>) -> Value {
    match node {
        Yaml::Value(Scalar::Boolean(value)) => Value::Bool(*value),
        Yaml::Value(Scalar::Integer(value)) => json!(value),
        Yaml::Value(Scalar::FloatingPoint(value)) => json!(value.0),
        Yaml::Value(Scalar::String(value)) | Yaml::Representation(value, _, _) => {
            Value::String(value.to_string())
        }
        Yaml::Sequence(items) => Value::Array(items.iter().map(json_of).collect()),
        Yaml::Mapping(entries) => Value::Object(
            entries
                .iter()
                .map(|(key, value)| {
                    let key = match json_of(key) {
                        Value::String(key) => key,
                        other => other.to_string(),
                    };
                    (key, json_of(value))
                })
                .collect(),
        ),
        Yaml::Tagged(_, inner) => json_of(inner),
        Yaml::Value(Scalar::Null) | Yaml::Alias(_) | Yaml::BadValue => Value::Null,
    }
}

/// Whether the first step of `result` passes when each job of `needs`
/// ended as `results` says, the plan found `jobs`, and the projects of
/// `failed` had a task that would fail before it runs.
fn result_passes(
    result: &Value,
    needs: &[String],
    results: &[&str],
    jobs: &str,
    failed: &str,
) -> bool {
    let step = &result["steps"][0];
    let mut command = Command::new("bash");
    command
        .arg("-c")
        .arg(step["run"].as_str().expect("the step runs a script"));
    command.env_clear();
    for (name, value) in step["env"].as_object().expect("the step has variables") {
        let value = value.as_str().unwrap_or_default();
        let given = needs
            .iter()
            .zip(results)
            .find(|(need, _)| value == format!("${{{{ needs.{need}.result }}}}"))
            .map(|(_, result)| (*result).to_owned())
            .or_else(|| (value == "${{ needs.plan.outputs.jobs }}").then(|| jobs.to_owned()))
            .or_else(|| (value == "${{ needs.plan.outputs.failed }}").then(|| failed.to_owned()))
            .unwrap_or_else(|| panic!("{name} reads {value}, which the test does not know"));
        command.env(name, given);
    }
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("bash runs")
        .success()
}

/// A job is cancelled, or never starts: the required check fails.
#[test]
fn a_job_that_is_cancelled_or_never_starts_fails_the_required_check() {
    let workflow = check_workflow();
    let jobs = workflow["jobs"].as_object().expect("the workflow has jobs");
    let result = &jobs["result"];
    assert_eq!(
        result["if"], "always()",
        "result runs when a job is cancelled"
    );
    assert_eq!(result["continue-on-error"], Value::Null);
    let needs: Vec<String> = result["needs"]
        .as_array()
        .expect("result needs the other jobs")
        .iter()
        .map(|need| need.as_str().unwrap_or_default().to_owned())
        .collect();
    let others: Vec<&String> = jobs.keys().filter(|name| *name != "result").collect();
    assert_eq!(
        needs.iter().collect::<Vec<_>>(),
        others,
        "result needs every job"
    );
    let states = ["success", "failure", "cancelled", "skipped", ""];
    let mut results = vec![""; needs.len()];
    for combination in 0..states
        .len()
        .pow(u32::try_from(needs.len()).expect("few jobs"))
    {
        let mut rest = combination;
        for result in &mut results {
            *result = states[rest % states.len()];
            rest /= states.len();
        }
        for jobs in ["[{\"projects\":[\"a\"]}]", "[]", ""] {
            for failed in ["[]", "[\"b\"]", ""] {
                let plan = results[needs.iter().position(|need| need == "plan").expect("plan")];
                let run = results[needs.iter().position(|need| need == "run").expect("run")];
                let passes = plan == "success"
                    && failed == "[]"
                    && (run == "success" || (run == "skipped" && jobs == "[]"));
                assert_eq!(
                    result_passes(result, &needs, &results, jobs, failed),
                    passes,
                    "{needs:?} ended {results:?}, with the jobs {jobs:?} and the failed {failed:?}"
                );
            }
        }
    }
}

/// A pull request comes from a fork: it gets no secret, and writes no mark
/// and no cache. No job adds a permission.
#[test]
fn a_pull_request_from_a_fork_gets_no_secret_and_writes_nothing() {
    let workflow = check_workflow();
    let events = workflow["on"].as_object().expect("the workflow has events");
    assert!(!events.contains_key("pull_request_target"));
    assert_eq!(workflow["permissions"], json!({"contents": "read"}));
    for (name, job) in workflow["jobs"].as_object().expect("the workflow has jobs") {
        assert_eq!(job["permissions"], Value::Null, "{name} adds a permission");
        for step in job["steps"].as_array().expect("a job has steps") {
            let text = step.to_string();
            assert!(!has_word(&text, "secrets"), "{name} reads a secret: {step}");
            let uses = step["uses"].as_str().unwrap_or_default();
            let writes = uses.starts_with("actions/cache/save")
                || uses.starts_with("actions/upload-artifact")
                || text.contains("github.token");
            let only_main = step["if"]
                .as_str()
                .is_some_and(|condition| condition.contains("env.MAIN == 'true'"));
            assert!(
                !writes || only_main,
                "{name} writes on a pull request: {step}"
            );
        }
    }
}

/// Whether `word` is in `text` with no letter, digit, or `_` next to it.
fn has_word(text: &str, word: &str) -> bool {
    let inside = |found: Option<char>| found.is_some_and(|c| c.is_alphanumeric() || c == '_');
    text.match_indices(word).any(|(at, _)| {
        !inside(text[..at].chars().next_back()) && !inside(text[at + word.len()..].chars().next())
    })
}

/// The step of `job` with the name or the id `step`.
fn step<'a>(workflow: &'a Value, job: &str, step: &str) -> &'a Value {
    workflow["jobs"][job]["steps"]
        .as_array()
        .expect("a job has steps")
        .iter()
        .find(|found| found["name"] == step || found["id"] == step)
        .unwrap_or_else(|| panic!("{job} has no step {step}"))
}

/// Runs the script of `step` in `folder` with `bash -e`, as a runner does,
/// with the variables of the step, `more`, and a `urepo` that `stand_in`
/// is the script of. Returns whether it passed.
fn run_step(folder: &Path, step: &Value, more: &[(&str, &str)], stand_in: &str) -> bool {
    let bin = folder.join("bin");
    fs::create_dir_all(&bin).expect("a folder is made");
    let urepo = bin.join("urepo");
    fs::write(&urepo, format!("#!/bin/bash\n{stand_in}")).expect("a file is written");
    Command::new("chmod")
        .arg("+x")
        .arg(&urepo)
        .status()
        .expect("chmod runs");
    let mut command = Command::new("bash");
    command
        .arg("-e")
        .arg("-c")
        .arg(step["run"].as_str().expect("the step runs a script"))
        .current_dir(folder)
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()));
    for (name, value) in step["env"].as_object().into_iter().flatten() {
        command.env(name, value.as_str().unwrap_or_default());
    }
    for (name, value) in more {
        command.env(name, value);
    }
    command
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .expect("bash runs")
        .success()
}

/// The value of `name` that a step wrote to the file of `GITHUB_OUTPUT`.
fn output(file: &Path, name: &str) -> Value {
    let text = fs::read_to_string(file).expect("the step wrote its outputs");
    let line = text
        .lines()
        .find_map(|line| line.strip_prefix(&format!("{name}=")))
        .unwrap_or_else(|| panic!("no output {name} in {text}"));
    serde_json::from_str(line).expect("the output is JSON")
}

/// A plan of `urepo run --dry-run --json` with two workspaces that have
/// work, one with nothing to do, and a task in two shards.
const PLAN: &str = r#"{"tasks": [
  {"task": "d:test", "state": "would run", "reason": "prices.py changed", "workspace": "py", "shard": null},
  {"task": "a:test", "state": "would run", "reason": "needs d", "workspace": "py", "shard": "1/2"},
  {"task": "a:test", "state": "would run", "reason": "needs d", "workspace": "py", "shard": "2/2"},
  {"task": "a:lint", "state": "cached", "reason": null, "workspace": "py", "shard": null},
  {"task": "b:test", "state": "cached", "reason": null, "workspace": "b", "shard": null},
  {"task": "c:build", "state": "would run", "reason": "index.html changed", "workspace": "c", "shard": null},
  {"task": "e:test", "state": "would fail", "reason": null, "workspace": "e", "shard": null}
]}"#;

/// Runs the step `plan` of the check workflow with a `urepo` that prints
/// `plan` and exits with `status` for `urepo run --dry-run --json`, and
/// returns whether it passed and its outputs `jobs` and `failed`.
fn plan_with(plan: &str, status: u8, runners: &str, workspaces: &str) -> (bool, Value, Value) {
    let workflow = check_workflow();
    let folder = tempfile::tempdir().expect("a temporary folder opens");
    let outputs = folder.path().join("outputs");
    fs::write(folder.path().join("plan.txt"), plan).expect("a file is written");
    let stand_in = format!(
        "case \"$*\" in\n  'run --dry-run --json') cat \"$PWD/plan.txt\"; exit {status} ;;\n  'list --json') echo '{{\"projects\": [{{\"project\": \"a\"}}, {{\"project\": \"b\"}}]}}' ;;\n  *) exit 3 ;;\nesac\n"
    );
    let mut step = step(&workflow, "plan", "plan").clone();
    step["env"]["RUNNERS"] = json!(runners);
    step["env"]["WORKSPACES"] = json!(workspaces);
    let passed = run_step(
        folder.path(),
        &step,
        &[("GITHUB_OUTPUT", outputs.to_str().expect("a path is text"))],
        &stand_in,
    );
    if !passed {
        return (false, Value::Null, Value::Null);
    }
    (true, output(&outputs, "jobs"), output(&outputs, "failed"))
}

/// The plan starts one unit for each workspace with work, and one more for
/// each shard, from the JSON of `urepo run --dry-run`, each in a job of its
/// own while they fit. A project whose task would fail before it runs gets
/// no job, and the plan still passes, so the other projects run and get
/// their marks.
#[test]
fn the_plan_starts_a_job_for_each_workspace_with_work_and_for_each_shard() {
    let (passed, jobs, failed) = plan_with(
        PLAN,
        1,
        r#"{"c:build": "large"}"#,
        r#"{"py": {"keep": "~/.cache/uv", "lock": "uv.lock"}}"#,
    );
    assert!(passed, "the plan passes when one task would fail");
    let job = |job: &str,
               runner: &str,
               tasks: &str,
               projects: Value,
               shard: &str,
               keep: &str,
               lock: &str| {
        json!({"job": job, "runner": runner, "units": [{"tasks": tasks, "shard": shard, "projects": projects.clone()}], "projects": projects, "keep": keep, "lock": lock})
    };
    assert_eq!(
        jobs,
        json!([
            job("c on large", "large", "c:build", json!(["c"]), "", "", ""),
            job(
                "py",
                "ubuntu-latest",
                "a:lint d:test",
                json!(["a", "d"]),
                "",
                "~/.cache/uv",
                "uv.lock"
            ),
            job(
                "a:test 1/2",
                "ubuntu-latest",
                "a:test",
                json!(["a"]),
                "1/2",
                "~/.cache/uv",
                "uv.lock"
            ),
            job(
                "a:test 2/2",
                "ubuntu-latest",
                "a:test",
                json!(["a"]),
                "2/2",
                "~/.cache/uv",
                "uv.lock"
            ),
        ])
    );
    assert_eq!(failed, json!(["e"]));
}

/// urepo cannot plan, such as for a file that breaks a rule: the plan
/// fails, so the required check fails.
#[test]
fn a_plan_that_urepo_cannot_make_fails_the_check() {
    let (passed, _, _) = plan_with("cannot read urepo.toml", 2, "{}", "{}");
    assert!(!passed);
}

/// A plan of `workspaces` workspaces with work, `shards` shards of one task
/// each, and the tasks of `runners` runners spread over them.
fn many(workspaces: usize, shards: usize, runners: usize) -> (String, String) {
    let mut tasks: Vec<Value> = (0..workspaces)
        .map(|index| {
            json!({"task": format!("p{index}:test"), "state": "would run", "reason": "first run", "workspace": format!("p{index}"), "shard": null})
        })
        .collect();
    for index in 0..shards {
        tasks.push(json!({"task": format!("s{index}:test"), "state": "would run", "reason": "first run", "workspace": format!("s{index}"), "shard": "1/1"}));
    }
    let named: serde_json::Map<String, Value> = (0..workspaces)
        .filter(|index| runners > 0 && index % 2 == 0)
        .map(|index| {
            (
                format!("p{index}:test"),
                json!(format!("r{}", index % runners)),
            )
        })
        .collect();
    (
        json!({ "tasks": tasks }).to_string(),
        Value::Object(named).to_string(),
    )
}

/// GitHub runs at most 256 jobs of one matrix. Whole workspaces and shards
/// alike are joined into at most 256 jobs, a job holds the tasks of one
/// runner, and each unit of work is in exactly one job.
#[test]
fn more_jobs_than_a_matrix_holds_are_joined() {
    for (workspaces, shards, runners) in [
        (300, 0, 0),
        (0, 300, 0),
        (30, 250, 10),
        (300, 4, 1),
        (256, 0, 0),
        (257, 0, 3),
    ] {
        let (plan, named) = many(workspaces, shards, runners);
        let (passed, jobs, failed) = plan_with(&plan, 0, &named, "{}");
        assert!(passed, "{workspaces} {shards} {runners}");
        assert_eq!(failed, json!([]));
        let jobs = jobs.as_array().expect("the jobs are a list");
        let shown = format!(
            "{workspaces} workspaces, {shards} shards, {runners} runners: {} jobs",
            jobs.len()
        );
        assert!(jobs.len() <= 256, "{shown}");
        if workspaces + shards <= 256 {
            assert_eq!(jobs.len(), workspaces + shards, "{shown}");
        }
        let mut units: Vec<String> = jobs
            .iter()
            .flat_map(|job| job["units"].as_array().expect("units").clone())
            .map(|unit| format!("{} {}", unit["tasks"], unit["shard"]))
            .collect();
        assert_eq!(units.len(), workspaces + shards, "{shown}");
        units.sort();
        units.dedup();
        assert_eq!(
            units.len(),
            workspaces + shards,
            "each unit is in one job: {shown}"
        );
        for job in jobs {
            let runner = job["runner"].as_str().expect("a runner");
            let named: Value = serde_json::from_str(&named).expect("JSON");
            for unit in job["units"].as_array().expect("units") {
                let task = unit["tasks"].as_str().expect("tasks");
                let own = named[task].as_str().unwrap_or("ubuntu-latest");
                assert_eq!(own, runner, "{task} runs on its runner: {shown}");
            }
        }
    }
}

/// Runs the step `Run the tasks` of a job of `units` in a folder, with a
/// `urepo` that prints what the real `urepo run <tasks> --json` printed in
/// `repo`. Returns whether it passed, the marks that it wrote, and the
/// summary.
fn run_tasks(repo: &Repo, units: &Value) -> (bool, Value, String) {
    let workflow = check_workflow();
    let mut run = step(&workflow, "run", "Run the tasks").clone();
    let folder = tempfile::tempdir().expect("a temporary folder opens");
    let mut cases = String::new();
    for (index, unit) in units.as_array().expect("units").iter().enumerate() {
        let tasks = unit["tasks"].as_str().expect("tasks");
        let mut arguments = vec!["run"];
        arguments.extend(tasks.split(' '));
        arguments.push("--json");
        let printed = repo.urepo(&arguments);
        let file = folder.path().join(format!("printed-{index}"));
        fs::write(&file, &printed.out).expect("a file is written");
        cases.push_str(&format!(
            "  'run {tasks} --json') echo \"$UREPO_SHARD\" >> \"$PWD/shards\"; cat '{}'; exit {} ;;\n",
            file.display(),
            printed.status
        ));
    }
    let stand_in = format!("case \"$*\" in\n{cases}  *) exit 3 ;;\nesac\n");
    run["env"] = json!({"UNITS": units.to_string(), "JOB": "0"});
    let summary = folder.path().join("summary");
    let home = folder.path().join("home");
    let passed = run_step(
        folder.path(),
        &run,
        &[
            (
                "GITHUB_STEP_SUMMARY",
                summary.to_str().expect("a path is text"),
            ),
            (
                "RUNNER_TEMP",
                folder.path().to_str().expect("a path is text"),
            ),
            ("HOME", home.to_str().expect("a path is text")),
        ],
        &stand_in,
    );
    let marks = fs::read_to_string(folder.path().join("urepo-mark/0.json"))
        .map(|text| serde_json::from_str(&text).expect("the marks are JSON"))
        .unwrap_or(Value::Null);
    let summary = fs::read_to_string(summary).unwrap_or_default();
    (passed, marks, summary)
}

/// The mark of a project comes from the results of its own tasks: one
/// project that fails in a job marks no other project of that job failed.
/// The job fails, and its summary shows the table of `urepo run`.
#[test]
fn a_job_marks_each_project_from_the_results_of_its_own_tasks() {
    let repo = Repo::acme();
    repo.fail("c");
    let units = json!([
        {"tasks": "d:test c:build", "shard": "", "projects": ["c", "d"]},
        {"tasks": "a:test", "shard": "1/2", "projects": ["a"]},
    ]);
    let (passed, marks, summary) = run_tasks(&repo, &units);
    assert!(!passed, "a task failed");
    assert_eq!(marks, json!({"a": "passed", "c": "failed", "d": "passed"}));
    assert!(summary.contains("d:test"), "{summary}");
    assert!(summary.contains("c:build"), "{summary}");
}

/// A unit that urepo cannot run marks each of its projects failed.
#[test]
fn a_unit_that_urepo_cannot_run_marks_its_projects_failed() {
    let repo = Repo::acme();
    let units = json!([
        {"tasks": "nothing:here", "shard": "", "projects": ["e"]},
        {"tasks": "d:test", "shard": "", "projects": ["d"]},
    ]);
    let (passed, marks, _) = run_tasks(&repo, &units);
    assert!(!passed);
    assert_eq!(marks, json!({"d": "passed", "e": "failed"}));
}

/// A project passes only when every job that ran its tasks passed. A
/// project with work and no result failed, a project whose task would fail
/// before it runs failed, and a project with no work passed.
#[test]
fn a_project_is_marked_passed_only_when_each_of_its_jobs_passed() {
    let workflow = check_workflow();
    let mark = step(&workflow, "result", "Mark each project");
    let mut mark = mark.clone();
    mark["env"] = json!({
        "PROJECTS": r#"["a", "b", "c", "d", "e"]"#,
        "JOBS": r#"[{"projects": ["a", "d"]}, {"projects": ["a"]}, {"projects": ["c"]}]"#,
        "FAILED": r#"["e"]"#,
    });
    let folder = tempfile::tempdir().expect("a temporary folder opens");
    fs::create_dir_all(folder.path().join("urepo-mark")).expect("a folder is made");
    fs::write(
        folder.path().join("urepo-mark/0.json"),
        r#"{"a": "passed", "d": "passed"}"#,
    )
    .expect("a file is written");
    fs::write(
        folder.path().join("urepo-mark/1.json"),
        r#"{"a": "failed"}"#,
    )
    .expect("a file is written");
    assert!(run_step(folder.path(), &mark, &[], "exit 3"));
    let marks: Value = serde_json::from_str(
        &fs::read_to_string(folder.path().join("urepo-marks/marks.json")).expect("marks"),
    )
    .expect("the marks are JSON");
    assert_eq!(
        marks,
        json!({"a": "failed", "b": "passed", "c": "failed", "d": "passed", "e": "failed"})
    );
}

/// A workflow that urepo did not write is in the way: `urepo init` changes
/// nothing, and leaves no `urepo.toml` behind in a new repository.
#[test]
fn init_never_changes_a_workflow_that_urepo_did_not_write() {
    let repo = Repo::acme_without_file();
    repo.write(".github/workflows/check.yml", "name: Mine\n");
    let run = repo.urepo(&["init"]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert_eq!(
        run.err,
        ".github/workflows/check.yml is not a file that urepo wrote\n  fix: move .github/workflows/check.yml to another name, then run urepo init\n"
    );
    assert_eq!(repo.read(".github/workflows/check.yml"), "name: Mine\n");
    assert!(!repo.root().join("urepo.toml").exists());
}
