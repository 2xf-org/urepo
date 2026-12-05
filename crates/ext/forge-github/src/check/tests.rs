//! The tests of the check workflow and the marks.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::Path;

use serde_json::{Value, json};
use urepo_api::{Config, Environment, ForgeChecks, Mark, Marks};
use urepo_sys::sim::World;
use zip::write::SimpleFileOptions;

use crate::GitHub;
use crate::tests::{acme, checks, commit, json_answer, parsed, world};

fn marks_archive(marks: &str) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file(
        "marks.json",
        SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored),
    )
    .unwrap();
    zip.write_all(marks.as_bytes()).unwrap();
    zip.finish().unwrap().into_inner()
}

fn runs_call() -> String {
    format!(
        "GET /repos/acme/acme/actions/runs?head_sha={}&branch=main&status=completed&per_page=100",
        commit()
    )
}

fn run(branch: &str, event: &str) -> Value {
    json!({"workflow_runs": [{
        "id": 7,
        "head_sha": commit().as_str(),
        "head_branch": branch,
        "event": event,
    }]})
}

#[test]
fn the_marks_of_a_commit_come_from_its_check_on_main() {
    for event in ["push", "workflow_dispatch"] {
        assert_eq!(
            marks_of(&run("main", event)).unwrap().projects["c"],
            Mark::Failed,
            "{event}"
        );
    }
}

/// The marks that the forge reads when the runs of the commit are `runs`,
/// and run 7 left the artifact.
fn marks_of(runs: &Value) -> Option<Marks> {
    let answers = BTreeMap::from([
        json_answer(&runs_call(), runs),
        json_answer(
            "GET /repos/acme/acme/actions/runs/7/artifacts?name=urepo-marks",
            &json!({"artifacts": [{"name": "urepo-marks", "expired": false, "archive_download_url": "https://api.github.com/artifacts/9/zip"}]}),
        ),
        (
            "GET /artifacts/9/zip".to_owned(),
            (200, marks_archive(r#"{"a": "passed", "c": "failed"}"#)),
        ),
    ]);
    let (mut world, _) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    world
        .run(async |sys| forge.marks(sys, &commit()).await)
        .finished()
        .unwrap()
        .unwrap()
}

#[test]
fn a_run_from_another_branch_or_event_leaves_no_marks() {
    for (branch, event) in [
        ("feature", "push"),
        ("main", "pull_request"),
        ("main", "workflow_run"),
    ] {
        assert_eq!(marks_of(&run(branch, event)), None, "{branch} {event}");
    }
}

#[test]
fn each_job_installs_the_pinned_urepo_and_no_steps_of_the_repository() {
    let mut world = World::new(5);
    world.files_mut().write(
        "/work/acme/.urepo/steps.yml",
        "- name: Install the dependencies\n  run: npm ci\n",
    );
    let files = checks(&mut world, &acme());
    for file in &files {
        assert!(!file.text.contains("npm ci"), "{}", file.path);
        assert!(
            file.text
                .contains("releases/download/v202701.1.0/install.sh | UREPO_VERSION=202701.1.0 sh"),
            "{}",
            file.path
        );
    }
}

#[test]
fn the_check_keeps_the_cache_without_what_stays_on_one_machine() {
    let files = checks(&mut World::new(5), &Config::default());
    assert_eq!(
        files[0]
            .text
            .matches("            ~/.urepo/cache\n            !~/.urepo/cache/machine\n")
            .count(),
        2
    );
}

#[test]
fn the_check_workflow_of_acme_is_its_golden_file() {
    let config = Config {
        urepo: "202701.1.0".to_owned(),
        environments: ["dev", "qa", "prod"]
            .iter()
            .map(|name| Environment {
                name: (*name).to_owned(),
                auto: *name == "dev" || *name == "qa",
                approve: Vec::new(),
            })
            .collect(),
        ..Config::default()
    };
    let files = checks(&mut World::new(5), &config);
    assert_eq!(files[0].path, ".github/workflows/check.yml");
    assert_eq!(files[0].text, include_str!("../../tests/golden/check.yml"));
}

/// The check workflow of `acme`, read as GitHub reads it.
fn check_workflow() -> Value {
    parsed(&checks(&mut World::new(5), &acme())[0].text)
}

#[test]
fn the_result_job_runs_always_and_reads_the_result_of_every_other_job() {
    let workflow = check_workflow();
    let jobs = workflow["jobs"].as_object().unwrap();
    let result = &jobs["result"];
    assert_eq!(
        result["if"], "always()",
        "result runs when a job is cancelled"
    );
    let others: Vec<&String> = jobs.keys().filter(|name| *name != "result").collect();
    let needs: Vec<&str> = result["needs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|need| need.as_str().unwrap())
        .collect();
    assert_eq!(needs, others, "result waits for every job");
    let check = &result["steps"][0];
    assert_eq!(
        check["if"],
        Value::Null,
        "the check of the results always runs"
    );
    let script = check["run"].as_str().unwrap();
    for need in needs {
        let variable = check["env"]
            .as_object()
            .unwrap()
            .iter()
            .find(|(_, value)| **value == format!("${{{{ needs.{need}.result }}}}"))
            .map(|(name, _)| name.clone())
            .unwrap_or_else(|| panic!("result does not read the result of {need}"));
        assert!(
            script.contains(&format!("[ \"${variable}\" = success ]")),
            "result passes only when {need} is success: {script}"
        );
    }
    for (name, job) in jobs {
        assert_eq!(job["continue-on-error"], Value::Null, "{name}");
        for step in job["steps"].as_array().unwrap() {
            assert_eq!(step["continue-on-error"], Value::Null, "{name}");
        }
    }
}

#[test]
fn a_pull_request_gets_no_secret_and_only_main_writes_a_mark_or_the_cache() {
    let workflow = check_workflow();
    let events = workflow["on"].as_object().unwrap();
    assert!(!events.contains_key("pull_request_target"));
    assert_eq!(workflow["permissions"], json!({"contents": "read"}));
    let text = &checks(&mut World::new(5), &acme())[0].text;
    assert!(
        !text.contains("secrets."),
        "no job of the check reads a secret"
    );
    for (name, job) in workflow["jobs"].as_object().unwrap() {
        assert_eq!(job["permissions"], Value::Null, "{name} adds no permission");
        for step in job["steps"].as_array().unwrap() {
            let uses = step["uses"].as_str().unwrap_or_default();
            let writes = uses.starts_with("actions/cache/save")
                || (uses.starts_with("actions/upload-artifact")
                    && step["with"]["name"] == "urepo-marks");
            if writes {
                let only_main = step["if"]
                    .as_str()
                    .is_some_and(|condition| condition.contains("github.ref == 'refs/heads/main'"));
                assert!(only_main, "{name} writes on a pull request too: {step}");
            }
        }
    }
}
