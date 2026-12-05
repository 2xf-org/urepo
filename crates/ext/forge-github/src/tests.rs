//! The calls of the forge to GitHub, answered by a simulated GitHub.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use urepo_api::{Build, DeployConfig, Environment, Mark, Workspace};
use urepo_sys::sim::{Behaviour, World};
use urepo_sys::{Request as HttpRequest, Response, Timestamp};
use zip::write::SimpleFileOptions;

use super::*;

/// The requests that the simulated GitHub got, as `METHOD path` and body.
type Seen = Arc<Mutex<Vec<(String, Value)>>>;

/// A world with a token and a repository, and a GitHub that answers each
/// `METHOD path` with a status and a body from `answers`.
fn world(answers: BTreeMap<String, (u16, Vec<u8>)>) -> (World, Seen) {
    let mut world = World::new(5);
    world.set_variable("GITHUB_TOKEN", "token");
    world.set_variable("GITHUB_REPOSITORY", "acme/acme");
    let seen: Seen = Arc::default();
    let kept = Arc::clone(&seen);
    world.serve(
        "https://api.github.com",
        move |request: &HttpRequest, _: Timestamp| {
            let target = request.url.trim_start_matches("https://api.github.com");
            let call = format!("{} {target}", request.method.as_str());
            let body = serde_json::from_slice(&request.body).unwrap_or(Value::Null);
            kept.lock().unwrap().push((call.clone(), body));
            let (status, body) = answers
                .get(&call)
                .cloned()
                .unwrap_or((404, b"{\"message\": \"Not Found\"}".to_vec()));
            Response {
                status,
                headers: Vec::new(),
                body,
            }
        },
    );
    (world, seen)
}

fn json_answer(call: &str, value: &Value) -> (String, (u16, Vec<u8>)) {
    (call.to_owned(), (200, serde_json::to_vec(value).unwrap()))
}

fn commit() -> Commit {
    "3e1f0c2aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".parse().unwrap()
}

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
fn deployments_read_with_their_newest_state_and_build() {
    let answers = BTreeMap::from([
        json_answer(
            "GET /repos/acme/acme/deployments?task=urepo:c&environment=qa&per_page=100",
            &json!([
                {"id": 2, "sha": "3e1f0c2", "payload": {"build": "b2", "keep": ["c/dist"]}},
                {"id": 1, "sha": "8d2c7f0", "payload": {"build": "b1", "keep": ["c/dist"]}},
            ]),
        ),
        json_answer(
            "GET /repos/acme/acme/deployments/2/statuses?per_page=1",
            &json!([{"state": "failure"}]),
        ),
        json_answer(
            "GET /repos/acme/acme/deployments/1/statuses?per_page=1",
            &json!([{"state": "inactive"}]),
        ),
    ]);
    let (mut world, _) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let deployments = world
        .run(async |sys| forge.record(sys, "c", "qa").await)
        .finished()
        .unwrap()
        .unwrap();
    let found: Vec<(&str, &str, &str, DeployState)> = deployments
        .iter()
        .map(|deployment| {
            (
                deployment.id.as_str(),
                deployment.build.commit.as_str(),
                deployment.build.digest.as_str(),
                deployment.state,
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("2", "3e1f0c2", "b2", DeployState::Failed),
            ("1", "8d2c7f0", "b1", DeployState::Succeeded)
        ]
    );
    assert_eq!(deployments[0].build.keep, ["c/dist"]);
    assert_eq!(deployments[0].build.project, "c");
    assert_eq!(deployments[0].environment, "qa");
}

#[test]
fn a_deploy_record_without_a_build_is_refused() {
    for payload in [
        json!({"build": null}),
        json!({"build": "", "keep": ["c/dist"]}),
        json!({"build": "b2"}),
        json!({"build": "b2", "keep": []}),
        json!({"build": "b2", "keep": [3]}),
        json!({"build": "b2", "keep": [], "image": 3}),
    ] {
        let answers = BTreeMap::from([
            json_answer(
                "GET /repos/acme/acme/deployments?task=urepo:c&environment=qa&per_page=100",
                &json!([{"id": 2, "sha": "3e1f0c2", "payload": payload}]),
            ),
            json_answer(
                "GET /repos/acme/acme/deployments/2/statuses?per_page=1",
                &json!([{"state": "success"}]),
            ),
        ]);
        let (mut world, _) = world(answers);
        let forge = GitHub::new(Path::new("/work/acme"));
        let error = world
            .run(async |sys| forge.record(sys, "c", "qa").await)
            .finished()
            .unwrap()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("the GitHub deployment 2 of c to qa names no build"),
            "{payload}: {error}"
        );
    }
}

#[test]
fn a_deployment_of_another_tool_is_left_out() {
    let answers = BTreeMap::from([json_answer(
        "GET /repos/acme/acme/deployments?task=urepo:c&environment=qa&per_page=100",
        &json!([{"id": 2, "sha": "3e1f0c2", "payload": {"request": null}}]),
    )]);
    let (mut world, seen) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let deployments = world
        .run(async |sys| forge.record(sys, "c", "qa").await)
        .finished()
        .unwrap()
        .unwrap();
    assert!(deployments.is_empty());
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_deploy_is_a_deployment_with_its_states() {
    let answers = BTreeMap::from([
        json_answer("POST /repos/acme/acme/deployments", &json!({"id": 42})),
        json_answer(
            "POST /repos/acme/acme/deployments/42/statuses",
            &json!({"id": 1}),
        ),
    ]);
    let (mut world, seen) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let build = Build {
        project: "c".to_owned(),
        commit: commit(),
        digest: "b2".to_owned(),
        keep: vec!["c/dist".to_owned()],
        image: None,
    };
    world
        .run(async |sys| {
            let deployment = Deployment {
                id: String::new(),
                environment: "dev".to_owned(),
                build: build.clone(),
                state: DeployState::Running,
                by: None,
                force: None,
            };
            let id = forge.add_record(sys, &deployment).await.unwrap();
            assert_eq!(id, "42");
            forge
                .set_state(sys, &id, DeployState::Succeeded)
                .await
                .unwrap();
        })
        .finished()
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].0, "POST /repos/acme/acme/deployments");
    assert_eq!(seen[0].1["ref"], commit().as_str());
    assert_eq!(seen[0].1["task"], "urepo:c");
    assert_eq!(seen[0].1["environment"], "dev");
    assert_eq!(
        seen[0].1["payload"],
        json!({"build": "b2", "keep": ["c/dist"], "image": null, "by": null, "force": null})
    );
    assert_eq!(seen[0].1["required_contexts"], json!([]));
    assert_eq!(seen[1].1, json!({"state": "in_progress"}));
    assert_eq!(seen[2].1, json!({"state": "success"}));
}

#[test]
fn a_request_is_a_dispatch_to_the_deploy_workflow() {
    let answers = BTreeMap::from([(
        "POST /repos/acme/acme/dispatches".to_owned(),
        (204, Vec::new()),
    )]);
    let (mut world, seen) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let request = Request {
        project: "c".to_owned(),
        environment: "qa".to_owned(),
        commit: commit(),
        approve: false,
        force: None,
        by: None,
    };
    world
        .run(async |sys| forge.request(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        seen.lock().unwrap()[0].1,
        json!({"event_type": "urepo-deploy", "client_payload": {"project": "c", "environment": "qa", "commit": commit().as_str()}})
    );
}

#[test]
fn a_refused_token_names_the_fix() {
    let answers = BTreeMap::from([(
        "POST /repos/acme/acme/dispatches".to_owned(),
        (401, br#"{"message": "Bad credentials"}"#.to_vec()),
    )]);
    let (mut world, _) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let request = Request {
        project: "c".to_owned(),
        environment: "qa".to_owned(),
        commit: commit(),
        approve: false,
        force: None,
        by: None,
    };
    let error = world
        .run(async |sys| forge.request(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "GitHub refused POST /repos/acme/acme/dispatches with status 401: Bad credentials\n  fix: gh auth login, or set GITHUB_TOKEN to a token that works"
    );
}

#[test]
fn without_a_variable_the_token_comes_from_gh_and_the_repository_from_origin() {
    let mut world = World::new(5);
    world.process(|invocation| match invocation.command.program.as_str() {
        "gh" => Some(Behaviour::exit(0).stdout("from-gh\n")),
        "git" => Some(Behaviour::exit(0).stdout("git@github.com:acme/acme.git\n")),
        _ => None,
    });
    let authorization: Arc<Mutex<Option<String>>> = Arc::default();
    let kept = Arc::clone(&authorization);
    world.serve(
        "https://api.github.com",
        move |request: &HttpRequest, _: Timestamp| {
            *kept.lock().unwrap() = request.header("Authorization").map(str::to_owned);
            assert_eq!(
                request.url,
                "https://api.github.com/repos/acme/acme/dispatches"
            );
            Response {
                status: 204,
                headers: Vec::new(),
                body: Vec::new(),
            }
        },
    );
    let forge = GitHub::new(Path::new("/work/acme"));
    let request = Request {
        project: "c".to_owned(),
        environment: "qa".to_owned(),
        commit: commit(),
        approve: false,
        force: None,
        by: None,
    };
    world
        .run(async |sys| forge.request(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        authorization.lock().unwrap().as_deref(),
        Some("Bearer from-gh")
    );
}

#[test]
fn only_a_deploy_event_on_main_deploys_here() {
    let forge = GitHub::new(Path::new("/work/acme"));
    let here = |variables: &[(&str, &str)]| {
        let mut world = World::new(5);
        for (name, value) in variables {
            world.set_variable(*name, *value);
        }
        world
            .run(async |sys| forge.deploys_here(sys))
            .finished()
            .unwrap()
    };
    let deploy_job = [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_REF", "refs/heads/main"),
        (
            "GITHUB_WORKFLOW_REF",
            "acme/acme/.github/workflows/deploy.yml@refs/heads/main",
        ),
        ("GITHUB_EVENT_NAME", "workflow_run"),
    ];
    assert!(here(&deploy_job));
    assert!(!here(&deploy_job[..3]));
    let mut branch = deploy_job;
    branch[1] = ("GITHUB_REF", "refs/heads/feature");
    assert!(!here(&branch));
    let mut file_of_a_branch = deploy_job;
    file_of_a_branch[2] = (
        "GITHUB_WORKFLOW_REF",
        "acme/acme/.github/workflows/deploy.yml@refs/heads/feature",
    );
    assert!(!here(&file_of_a_branch));
    let mut check = deploy_job;
    check[3] = ("GITHUB_EVENT_NAME", "push");
    assert!(!here(&check));
    assert!(!here(&[]));
}

/// The workflows of the repository at `/work/acme` in `world`.
fn checks(world: &mut World, config: &Config) -> Vec<ForgeFile> {
    let forge = GitHub::new(Path::new("/work/acme"));
    world
        .run(async |sys| forge.checks(sys, config, &[]))
        .finished()
        .unwrap()
        .unwrap()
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
fn the_workflows_of_acme_are_their_golden_files() {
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
    assert_eq!(files[0].text, include_str!("../tests/golden/check.yml"));
    assert_eq!(files[1].path, ".github/workflows/deploy.yml");
    assert_eq!(files[1].text, include_str!("../tests/golden/deploy.yml"));
}

fn acme() -> Config {
    Config {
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
    }
}

#[test]
fn one_deploy_job_of_a_project_runs_in_an_environment_at_a_time() {
    let files = checks(&mut World::new(5), &acme());
    for environment in ["dev", "qa", "prod"] {
        assert!(files[1].text.contains(&format!(
            "group: deploy-${{{{ needs.plan.outputs.project }}}}-{environment}\n"
        )));
    }
}

#[test]
fn each_environment_has_its_own_job_and_its_own_secrets() {
    let text = checks(&mut World::new(5), &acme()).remove(1).text;
    for environment in ["dev", "qa", "prod"] {
        assert!(
            text.contains(&format!("  deploy-{environment}:\n"))
                && text.contains(&format!("      name: {environment}\n")),
            "{environment}"
        );
    }
    assert_eq!(text.matches("SECRETS: ${{ toJSON(secrets) }}").count(), 3);
}

#[test]
fn an_automatic_environment_deploys_in_the_same_run_and_asks_for_no_other_run() {
    let text = checks(&mut World::new(5), &acme()).remove(1).text;
    assert!(
        text.contains("    needs: [plan, deploy-dev]\n"),
        "qa is automatic"
    );
    assert!(text.contains("    needs: [plan]\n    if: ${{ !cancelled() && needs.plan.result == 'success' && needs.plan.outputs.environment == 'prod' }}"), "prod is not");
    assert!(!text.contains("dispatches"));
    assert!(!text.contains("contents: write"));
    assert_eq!(text.matches("contents: read").count(), 4);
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
fn every_job_runs_on_the_runner_of_the_check() {
    let config = Config {
        runner: Some("large".to_owned()),
        ..Config::default()
    };
    for file in checks(&mut World::new(5), &config) {
        let jobs = file.text.matches("runs-on:").count();
        assert!(jobs > 0, "{}", file.path);
        assert_eq!(
            file.text.matches("runs-on: large\n").count(),
            jobs,
            "{}",
            file.path
        );
    }
}

#[test]
fn a_deploy_job_puts_back_the_check_results_of_each_deployed_project() {
    let project = |name: &str, deploy: Option<DeployConfig>| Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "js".to_owned(),
        workspace: Workspace::default(),
        locked: None,
        needs: Vec::new(),
        deploy,
        tasks: Vec::new(),
        services: None,
        tools: Vec::new(),
    };
    let wrangler = DeployConfig {
        extension: Some("wrangler".to_owned()),
        ..DeployConfig::default()
    };
    let projects = [project("site", Some(wrangler)), project("design", None)];
    let forge = GitHub::new(Path::new("/work/acme"));
    let files = World::new(5)
        .run(async |sys| forge.checks(sys, &acme(), &projects))
        .finished()
        .unwrap()
        .unwrap();
    let text = &files[1].text;
    let restore = "          key: urepo-${{ runner.os }}-site-${{ github.sha }}\n          restore-keys: urepo-${{ runner.os }}-site-\n";
    assert_eq!(text.matches(restore).count(), 3, "one in each job");
    assert!(!text.contains("-design-"), "design is not deployed");
}

#[test]
fn an_environment_without_auto_deploys_only_on_a_request_for_it() {
    let mut config = acme();
    for environment in &mut config.environments {
        environment.auto = false;
    }
    let text = checks(&mut World::new(5), &config).remove(1).text;
    for environment in ["qa", "prod"] {
        assert!(
            text.contains(&format!("  deploy-{environment}:\n    needs: [plan]\n    if: ${{{{ !cancelled() && needs.plan.result == 'success' && needs.plan.outputs.environment == '{environment}' }}}}\n")),
            "{environment}"
        );
    }
    assert!(!text.contains("deploy-dev.outputs"));
}
