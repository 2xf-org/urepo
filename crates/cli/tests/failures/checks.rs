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
    repo.commit("init");
    let text = repo.read(".github/workflows/check.yml");
    let documents = Yaml::load_from_str(&text).expect("the workflow is YAML");
    json_of(&documents[0])
}

fn json_of(node: &Yaml<'_>) -> Value {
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
/// ended as `results` says, and the plan found `jobs`.
fn result_passes(result: &Value, needs: &[String], results: &[&str], jobs: &str) -> bool {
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
#[ignore = "C1: urepo init is not built yet"]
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
    let states = ["success", "failure", "cancelled", "skipped"];
    for (index, _) in needs.iter().enumerate() {
        for state in states {
            let mut results = vec!["success"; needs.len()];
            results[index] = state;
            for jobs in ["[{\"project\":\"a\"}]", "[]"] {
                let skipped_with_no_work =
                    state == "skipped" && needs[index] != "plan" && jobs == "[]";
                assert_eq!(
                    result_passes(result, &needs, &results, jobs),
                    state == "success" || skipped_with_no_work,
                    "{} {state} with the jobs {jobs}",
                    needs[index]
                );
            }
        }
    }
}

/// A pull request comes from a fork: it gets no secret, and writes no mark
/// and no cache.
#[test]
#[ignore = "C1: urepo init is not built yet"]
fn a_pull_request_from_a_fork_gets_no_secret_and_writes_nothing() {
    let workflow = check_workflow();
    let events = workflow["on"].as_object().expect("the workflow has events");
    assert!(!events.contains_key("pull_request_target"));
    assert_eq!(workflow["permissions"], json!({"contents": "read"}));
    for (name, job) in workflow["jobs"].as_object().expect("the workflow has jobs") {
        assert_eq!(job["permissions"], Value::Null, "{name} adds no permission");
        for step in job["steps"].as_array().expect("a job has steps") {
            assert!(
                !step.to_string().contains("secrets."),
                "{name} reads a secret"
            );
            let uses = step["uses"].as_str().unwrap_or_default();
            let writes = uses.starts_with("actions/cache/save")
                || (uses.starts_with("actions/upload-artifact")
                    && step["with"]["name"] == "urepo-marks");
            let only_main = step["if"]
                .as_str()
                .is_some_and(|condition| condition.contains("github.ref == 'refs/heads/main'"));
            assert!(
                !writes || only_main,
                "{name} writes on a pull request: {step}"
            );
        }
    }
}
