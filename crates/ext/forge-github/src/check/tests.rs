//! The tests of the check workflow and the marks.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::path::Path;

use serde_json::{Value, json};
use urepo_api::{
    Config, DeployConfig, ForgeChecks, ForgeFile, Mark, Marks, Project, Task, Workspace,
};
use urepo_sys::sim::World;
use zip::write::SimpleFileOptions;

use crate::GitHub;
use crate::tests::{acme, checks, commit, json_answer, main_line, parsed, world};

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
        "GET /repos/acme/acme/actions/workflows/check.yml/runs?head_sha={}&branch=main&status=completed&per_page=100",
        commit()
    )
}

fn run(branch: &str, event: &str, path: &str) -> Value {
    json!({"workflow_runs": [{
        "id": 7,
        "path": path,
        "head_sha": commit().as_str(),
        "head_branch": branch,
        "event": event,
    }]})
}

const CHECK: &str = ".github/workflows/check.yml";

#[test]
fn the_marks_of_a_commit_come_from_its_check_on_main() {
    for event in ["push", "workflow_dispatch"] {
        assert_eq!(
            marks_of(&run("main", event, CHECK), &[commit().as_str()])
                .unwrap()
                .projects["c"],
            Mark::Failed,
            "{event}"
        );
    }
}

/// The marks that the forge reads when the runs of the commit are `runs`,
/// run 7 left the artifact, and `main` pointed at each of `line`.
fn marks_of(runs: &Value, line: &[&str]) -> Option<Marks> {
    let answers = BTreeMap::from([
        json_answer(&runs_call(), runs),
        json_answer(
            "GET /repos/acme/acme/actions/runs/7/artifacts?name=urepo-marks&per_page=100",
            &json!({"artifacts": [{"id": 9, "name": "urepo-marks", "expired": false, "archive_download_url": "https://api.github.com/artifacts/9/zip"}]}),
        ),
        (
            "GET /artifacts/9/zip".to_owned(),
            (200, marks_archive(r#"{"a": "passed", "c": "failed"}"#)),
        ),
    ]);
    let (mut world, _) = world(answers);
    main_line(&mut world, line);
    let forge = GitHub::new(Path::new("/work/acme"));
    world
        .run(async |sys| forge.marks(sys, &commit()).await)
        .finished()
        .unwrap()
        .unwrap()
}

#[test]
fn a_run_from_another_branch_event_or_workflow_leaves_no_marks() {
    for (branch, event, path) in [
        ("feature", "push", CHECK),
        ("main", "pull_request", CHECK),
        ("main", "workflow_run", CHECK),
        ("main", "push", ".github/workflows/other.yml"),
    ] {
        assert_eq!(
            marks_of(&run(branch, event, path), &[commit().as_str()]),
            None,
            "{branch} {event} {path}"
        );
    }
}

/// A run on a tag `main` gives the branch name `main` too. Its commit was
/// never on the line of `main`, so its marks count for nothing, even after
/// a merge makes that commit part of the history of `main`.
#[test]
fn a_run_on_a_tag_named_main_leaves_no_marks() {
    let merge = "9a9a9a9aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    assert_eq!(marks_of(&run("main", "push", CHECK), &[merge]), None);
}

#[test]
fn each_job_installs_the_pinned_urepo_after_a_check_against_the_lock() {
    let mut world = World::new(5);
    let files = checks(&mut world, &acme());
    for file in &files {
        let workflow = parsed(&file.text);
        for (name, job) in workflow["jobs"].as_object().unwrap() {
            let Some(install) = job["steps"]
                .as_array()
                .unwrap()
                .iter()
                .find(|step| step["name"] == "Install urepo")
            else {
                continue;
            };
            assert_eq!(install["env"]["VERSION"], "202701.1.0", "{name}");
            let script = install["run"].as_str().unwrap();
            assert!(script.contains("' urepo.lock)"), "{name}: {script}");
            assert!(script.contains("shasum -a 256 -c -"), "{name}: {script}");
            assert!(!script.contains("install.sh"), "{name}: {script}");
        }
    }
}

#[test]
fn the_check_keeps_the_cache_without_what_stays_on_one_machine() {
    let workflow = check_workflow();
    let mut kept = 0;
    for (name, job) in workflow["jobs"].as_object().unwrap() {
        for step in job["steps"].as_array().unwrap() {
            let path = step["with"]["path"].as_str().unwrap_or_default();
            let downloads = step["uses"]
                .as_str()
                .is_some_and(|uses| uses.starts_with("actions/download-artifact"));
            if path.contains("~/.urepo/cache") && !downloads {
                assert_eq!(
                    path, "~/.urepo/cache\n!~/.urepo/cache/machine\n",
                    "{name}: {step}"
                );
                kept += 1;
            }
        }
    }
    assert_eq!(kept, 4, "plan and run put back, run and result keep");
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
    assert_eq!(
        workflow["env"]["MAIN"],
        "${{ github.event_name == 'push' && github.ref == 'refs/heads/main' && github.ref_type == 'branch' }}",
        "a tag or a pull request named main is not the branch main"
    );
    let events = workflow["on"].as_object().unwrap();
    assert!(!events.contains_key("pull_request_target"));
    assert_eq!(workflow["permissions"], json!({"contents": "read"}));
    let text = &checks(&mut World::new(5), &acme())[0].text;
    assert!(
        !has_word(text, "secrets"),
        "no job of the check reads a secret"
    );
    for (name, job) in workflow["jobs"].as_object().unwrap() {
        let permissions = &job["permissions"];
        assert_eq!(*permissions, Value::Null, "{name} adds a permission");
        for step in job["steps"].as_array().unwrap() {
            if writes(step) {
                let only_main = step["if"]
                    .as_str()
                    .is_some_and(|condition| condition.contains("env.MAIN == 'true'"));
                assert!(only_main, "{name} writes on a pull request too: {step}");
            }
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

#[test]
fn the_word_test_finds_every_form_of_secrets() {
    for text in [
        "${{ toJSON(secrets) }}",
        "secrets.A",
        "x: ${{secrets['A']}}",
    ] {
        assert!(has_word(text, "secrets"), "{text}");
    }
    assert!(!has_word("no_secrets_here", "secrets"));
}

#[test]
fn a_job_gets_only_the_secrets_that_a_task_names() {
    let mut test = Task::new("test", vec!["pytest".to_owned()], "python");
    test.secrets = vec!["PAYMENTS_TOKEN".to_owned()];
    let mut project = project("a", None);
    project.tasks.push(test);
    let text = checks_of(&acme(), &[project]).remove(0).text;
    let workflow = parsed(&text);
    for (name, job) in workflow["jobs"].as_object().unwrap() {
        for step in job["steps"].as_array().unwrap() {
            let shown = step.to_string();
            if step["name"] == "Run the tasks" {
                assert_eq!(
                    step["env"]["PAYMENTS_TOKEN"],
                    "${{ secrets.PAYMENTS_TOKEN }}"
                );
                let reads = shown.matches("secrets").count();
                assert_eq!(reads, 1, "{shown}");
            } else {
                assert!(!has_word(&shown, "secrets"), "{name}: {shown}");
            }
        }
    }
}

/// Whether `step` writes: a cache, an artifact, or with the token of the
/// run.
fn writes(step: &Value) -> bool {
    let uses = step["uses"].as_str().unwrap_or_default();
    uses.starts_with("actions/cache/save")
        || uses.starts_with("actions/upload-artifact")
        || step.to_string().contains("github.token")
}

/// The names of the steps of `job` in order, by `name`, or else by `uses`.
fn steps(workflow: &Value, job: &str) -> Vec<String> {
    workflow["jobs"][job]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            step["name"]
                .as_str()
                .or_else(|| step["uses"].as_str())
                .unwrap()
                .to_owned()
        })
        .collect()
}

#[test]
fn the_plan_puts_back_the_results_of_main_before_it_plans() {
    let workflow = check_workflow();
    let plan = steps(&workflow, "plan");
    let restore = plan
        .iter()
        .position(|step| step == "Put back the task results of main")
        .unwrap();
    let find = plan
        .iter()
        .position(|step| step == "Find the jobs with work")
        .unwrap();
    assert!(restore < find, "{plan:?}");
    let step = &workflow["jobs"]["plan"]["steps"][restore];
    assert_eq!(
        step["uses"],
        "actions/cache/restore@0057852bfaa89a56745cba8c7296529d2fc39830"
    );
    assert_eq!(
        step["with"]["restore-keys"],
        "urepo-results-${{ runner.os }}-"
    );
    let script = workflow["jobs"]["plan"]["steps"][find]["run"]
        .as_str()
        .unwrap();
    assert!(
        script.starts_with(
            "urepo run --dry-run --json > plan.json || true\njq -e .tasks plan.json > /dev/null\n"
        ),
        "{script}"
    );
    let result = &workflow["jobs"]["result"]["steps"];
    let save = result.as_array().unwrap().last().unwrap();
    assert_eq!(
        save["uses"],
        "actions/cache/save@0057852bfaa89a56745cba8c7296529d2fc39830"
    );
    assert_eq!(
        save["with"]["key"],
        format!(
            "{}-${{{{ github.run_attempt }}}}",
            step["with"]["key"].as_str().unwrap()
        ),
        "each attempt saves its own entry, which the next run finds by its start"
    );
}

#[test]
fn a_job_runs_on_the_runner_of_its_tasks_when_a_task_names_one() {
    let mut test = Task::new("test", vec!["pytest".to_owned()], "python");
    test.runner = Some("gpu".to_owned());
    let mut project = project("a", None);
    project.tasks.push(test);
    let text = checks_of(&acme(), &[project]).remove(0).text;
    let workflow = parsed(&text);
    assert_eq!(workflow["jobs"]["run"]["runs-on"], "${{ matrix.runner }}");
    assert_eq!(workflow["jobs"]["plan"]["runs-on"], "ubuntu-latest");
    let plan = workflow["jobs"]["plan"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == "plan")
        .unwrap();
    assert_eq!(plan["env"]["RUNNERS"], r#"{"a:test":"gpu"}"#);
    assert_eq!(plan["env"]["RUNNER"], "ubuntu-latest");
}

#[test]
fn each_workspace_keeps_the_folders_of_its_language_by_its_lockfile() {
    let mut uv = project("a", None);
    uv.workspace = Workspace {
        path: "a".to_owned(),
        files: vec!["pyproject.toml".to_owned(), "uv.lock".to_owned()],
        lockfile: Some("uv.lock".to_owned()),
        keep: vec!["~/.cache/uv".to_owned()],
        ..Workspace::default()
    };
    let mut cargo = project("engine", None);
    cargo.workspace = Workspace {
        path: ".".to_owned(),
        files: vec!["Cargo.toml".to_owned()],
        keep: vec!["~/.cargo/registry".to_owned(), "target".to_owned()],
        ..Workspace::default()
    };
    let mut bare = project("d", None);
    bare.workspace.path = "d".to_owned();
    let text = checks_of(&acme(), &[uv, cargo, bare]).remove(0).text;
    let workflow = parsed(&text);
    let plan = workflow["jobs"]["plan"]["steps"]
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["id"] == "plan")
        .unwrap();
    let workspaces: Value =
        serde_json::from_str(plan["env"]["WORKSPACES"].as_str().unwrap()).unwrap();
    assert_eq!(
        workspaces,
        json!({
            ".": {"keep": "~/.cargo/registry\ntarget", "lock": "Cargo.toml"},
            "a": {"keep": "~/.cache/uv", "lock": "a/uv.lock"},
        })
    );
    let run = &workflow["jobs"]["run"]["steps"];
    let restore = run
        .as_array()
        .unwrap()
        .iter()
        .find(|step| step["name"] == "Put back the folders that the languages keep")
        .unwrap();
    assert_eq!(restore["if"], "matrix.keep != ''");
    assert_eq!(restore["with"]["path"], "${{ matrix.keep }}");
    assert_eq!(
        restore["with"]["restore-keys"],
        "urepo-keep-${{ runner.os }}-${{ steps.lock.outputs.lock }}-",
        "a job starts from the folders of the last run with the same lockfiles"
    );
    let save = run
        .as_array()
        .unwrap()
        .iter()
        .find(|step| {
            step["with"]["path"] == "${{ matrix.keep }}"
                && step["uses"] == "actions/cache/save@0057852bfaa89a56745cba8c7296529d2fc39830"
        })
        .unwrap();
    assert_eq!(save["with"]["key"], restore["with"]["key"]);
}

/// A job has the same steps for one project and for 300, and no step
/// names a project.
#[test]
fn the_steps_of_a_job_do_not_grow_with_the_projects() {
    let wrangler = DeployConfig {
        extension: Some("wrangler".to_owned()),
        ..DeployConfig::default()
    };
    let count = |projects: usize| {
        let projects: Vec<Project> = (0..projects)
            .map(|index| project(&format!("site{index}"), Some(wrangler.clone())))
            .collect();
        let files = checks_of(&acme(), &projects);
        files
            .iter()
            .map(|file| {
                let workflow = parsed(&file.text);
                let steps: usize = workflow["jobs"]
                    .as_object()
                    .unwrap()
                    .values()
                    .map(|job| job["steps"].as_array().map_or(0, Vec::len))
                    .sum();
                assert!(!file.text.contains("site1"), "{}", file.path);
                steps
            })
            .collect::<Vec<usize>>()
    };
    assert_eq!(count(1), count(300));
}

#[test]
fn a_file_without_environments_has_no_deploy_workflow_and_no_rules() {
    let files = checks(&mut World::new(5), &Config::default());
    assert_eq!(
        files
            .iter()
            .map(|file| file.path.as_str())
            .collect::<Vec<_>>(),
        [".github/workflows/check.yml"]
    );
    assert_eq!(
        GitHub::new(Path::new("/work/acme")).rules(&Config::default()),
        None
    );
}

#[test]
fn the_rules_name_each_environment_the_protection_of_main_and_the_tag_main() {
    let forge = GitHub::new(Path::new("/work/acme"));
    let mut config = acme();
    let rules = forge.rules(&config).unwrap();
    assert_eq!(
        rules.heading,
        "Only main deploys when GitHub holds these rules:"
    );
    let shown: Vec<(&str, &str)> = rules
        .rules
        .iter()
        .map(|rule| (rule.rule.as_str(), rule.place.as_str()))
        .collect();
    assert_eq!(
        shown,
        [
            (
                "dev, qa, and prod accept only main",
                "Settings, Environments, Deployment branches"
            ),
            (
                "main is protected, with a review and the check result required",
                "Settings, Branches"
            ),
            (
                "no one can make a tag named main",
                "Settings, Rules, Rulesets"
            ),
        ]
    );
    config.environments.truncate(2);
    assert_eq!(
        forge.rules(&config).unwrap().rules[0].rule,
        "dev and qa accept only main"
    );
    config.environments.truncate(1);
    assert_eq!(
        forge.rules(&config).unwrap().rules[0].rule,
        "dev accepts only main"
    );
}

/// With a bucket, the key that writes it lives in the environment `main`,
/// and each deploy environment holds a key of its own.
#[test]
fn the_rules_of_a_bucket_keep_its_key_in_the_environments() {
    let forge = GitHub::new(Path::new("/work/acme"));
    let mut config = acme();
    config.cache = Some(urepo_api::CacheConfig {
        bucket: "s3://acme-cache".to_owned(),
        endpoint: None,
    });
    let rules = forge.rules(&config).unwrap();
    assert_eq!(
        rules.heading,
        "Only main deploys and writes the bucket when GitHub holds these rules:"
    );
    let shown: Vec<&str> = rules.rules.iter().map(|rule| rule.rule.as_str()).collect();
    assert_eq!(
        shown[3..],
        [
            "the environment main accepts only main, and holds AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY of a key that writes the bucket",
            "dev holds a key that writes the bucket, and qa and prod one that reads it, with the same names",
            "no secret of the repository has the name of a key of the bucket",
        ]
    );
    config.environments.clear();
    assert_eq!(
        forge.rules(&config).unwrap().heading,
        "Only main writes the bucket when GitHub holds these rules:"
    );
}

/// With a bucket, only the jobs of a push to the branch `main` run in the
/// environment `main`, and only they get its key.
#[test]
fn only_a_check_of_a_push_to_main_gets_the_key_of_the_bucket() {
    let mut config = acme();
    config.cache = Some(urepo_api::CacheConfig {
        bucket: "s3://acme-cache".to_owned(),
        endpoint: None,
    });
    let workflow = parsed(&checks(&mut World::new(5), &config)[0].text);
    for job in ["plan", "run"] {
        assert_eq!(
            workflow["jobs"][job]["environment"],
            "${{ github.event_name == 'push' && github.ref == 'refs/heads/main' && github.ref_type == 'branch' && 'main' || '' }}",
            "{job}"
        );
    }
    assert_eq!(workflow["jobs"]["result"]["environment"], Value::Null);
    let text = checks(&mut World::new(5), &config)[0].text.clone();
    assert_eq!(
        text.matches("AWS_ACCESS_KEY_ID: ${{ secrets.AWS_ACCESS_KEY_ID }}")
            .count(),
        2,
        "the plan and the tasks read the bucket"
    );
    let plain = parsed(&checks(&mut World::new(5), &acme())[0].text);
    assert_eq!(plain["jobs"]["plan"]["environment"], Value::Null);
}

/// A project `name` in its own folder and workspace, with no task.
fn project(name: &str, deploy: Option<DeployConfig>) -> Project {
    Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "python".to_owned(),
        workspace: Workspace {
            path: name.to_owned(),
            ..Workspace::default()
        },
        locked: None,
        needs: Vec::new(),
        deploy,
        tasks: Vec::new(),
        services: None,
        tools: Vec::new(),
        failure: None,
    }
}

/// The workflows of `config` and `projects`.
fn checks_of(config: &Config, projects: &[Project]) -> Vec<ForgeFile> {
    let forge = GitHub::new(Path::new("/work/acme"));
    World::new(5)
        .run(async |sys| forge.checks(sys, config, projects))
        .finished()
        .unwrap()
        .unwrap()
}

#[test]
fn each_action_of_the_workflows_is_pinned_by_its_commit_with_its_version() {
    for file in checks(&mut World::new(5), &acme()) {
        let text = file.text.as_str();
        for line in text.lines().filter(|line| line.contains("- uses: ")) {
            let (_, action) = line.split_once("uses: ").expect("a step uses an action");
            let (name, rest) = action.split_once('@').expect("an action names its version");
            let (commit, version) = rest.split_once(" # v").unwrap_or((rest, ""));
            assert!(name.starts_with("actions/"), "{line}");
            assert!(
                commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()),
                "{line} is not pinned by its commit"
            );
            assert!(
                version.split('.').count() == 3,
                "{line} names no exact version"
            );
        }
    }
}
