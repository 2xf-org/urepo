//! The calls of the forge to GitHub, answered by a simulated GitHub.

use std::collections::BTreeMap;
use std::io::{Cursor, Write};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use urepo_api::{Environment, Mark};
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
        "GET /repos/acme/acme/actions/workflows/check.yml/runs?head_sha={}&branch=main&event=push&status=completed&per_page=100",
        commit()
    )
}

fn run(branch: &str) -> Value {
    json!({"workflow_runs": [{
        "id": 7,
        "path": ".github/workflows/check.yml",
        "head_sha": commit().as_str(),
        "head_branch": branch,
        "event": "push",
    }]})
}

#[test]
fn the_marks_of_a_commit_come_from_its_check_on_main() {
    let answers = BTreeMap::from([
        json_answer(&runs_call(), &run("main")),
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
    let marks = world
        .run(async |sys| forge.marks(sys, &commit()).await)
        .finished()
        .unwrap()
        .unwrap()
        .unwrap();
    assert_eq!(marks.projects["a"], Mark::Passed);
    assert_eq!(marks.projects["c"], Mark::Failed);
}

#[test]
fn a_run_from_another_branch_leaves_no_marks() {
    let (mut world, seen) = world(BTreeMap::from([json_answer(&runs_call(), &run("feature"))]));
    let forge = GitHub::new(Path::new("/work/acme"));
    let marks = world
        .run(async |sys| forge.marks(sys, &commit()).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(marks, None);
    assert_eq!(seen.lock().unwrap().len(), 1);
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
        .run(async |sys| forge.deployments(sys, "c", "qa").await)
        .finished()
        .unwrap()
        .unwrap();
    let found: Vec<(&str, &str, DeployState)> = deployments
        .iter()
        .map(|deployment| {
            (
                deployment.commit.as_str(),
                deployment.build.as_str(),
                deployment.state,
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("3e1f0c2", "b2", DeployState::Failed),
            ("8d2c7f0", "b1", DeployState::Succeeded)
        ]
    );
    assert_eq!(deployments[0].keep, ["c/dist"]);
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
    let deployment = Deployment {
        project: "c".to_owned(),
        environment: "dev".to_owned(),
        commit: commit(),
        build: "b2".to_owned(),
        keep: vec!["c/dist".to_owned()],
        state: DeployState::Running,
    };
    world
        .run(async |sys| {
            let id = forge.add_deployment(sys, &deployment).await.unwrap();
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
        json!({"build": "b2", "keep": ["c/dist"]})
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
    };
    world
        .run(async |sys| forge.request(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        seen.lock().unwrap()[0].1,
        json!({"event_type": "urepo-deploy", "client_payload": {"project": "c", "environment": "qa"}})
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
    };
    let error = world
        .run(async |sys| forge.request(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.message,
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
fn only_the_deploy_workflow_on_main_deploys_here() {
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
    ];
    assert!(here(&deploy_job));
    assert!(!here(&deploy_job[..2]));
    let mut branch = deploy_job;
    branch[1] = ("GITHUB_REF", "refs/heads/feature");
    assert!(!here(&branch));
    let mut check = deploy_job;
    check[2] = (
        "GITHUB_WORKFLOW_REF",
        "acme/acme/.github/workflows/check.yml@refs/heads/main",
    );
    assert!(!here(&check));
    assert!(!here(&[]));
}

#[test]
fn the_workflows_of_acme_are_their_golden_files() {
    let config = Config {
        environments: ["dev", "qa", "prod"]
            .iter()
            .map(|name| Environment {
                name: (*name).to_owned(),
                auto: *name == "dev",
            })
            .collect(),
        ..Config::default()
    };
    let files = GitHub::new(Path::new("/work/acme")).checks(&config);
    assert_eq!(files[0].path, ".github/workflows/check.yml");
    assert_eq!(files[0].text, include_str!("../tests/golden/check.yml"));
    assert_eq!(files[1].path, ".github/workflows/deploy.yml");
    assert_eq!(files[1].text, include_str!("../tests/golden/deploy.yml"));
}
