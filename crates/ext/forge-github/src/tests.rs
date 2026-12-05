//! The calls of the forge to GitHub, answered by a simulated GitHub.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use urepo_api::Environment;
use urepo_sys::sim::{Behaviour, World};
use urepo_sys::{Request as HttpRequest, Response, Timestamp};

use saphyr::{LoadableYamlNode, Scalar, Yaml};

use super::*;
use urepo_api::{Commit, ForgeChecks, ForgeDeploys, ForgeFile, Request};

/// One request that the simulated GitHub got.
#[derive(Clone, Debug)]
pub(crate) struct Call {
    /// `METHOD path`.
    pub(crate) call: String,
    /// The body, as JSON, or `null`.
    pub(crate) body: Value,
}

/// The requests that the simulated GitHub got, in order.
pub(crate) type Seen = Arc<Mutex<Vec<Call>>>;

/// A world with a token and a repository, and a GitHub that answers each
/// `METHOD path` with a status and a body from `answers`.
pub(crate) fn world(answers: BTreeMap<String, (u16, Vec<u8>)>) -> (World, Seen) {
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
            kept.lock().unwrap().push(Call {
                call: call.clone(),
                body,
            });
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

pub(crate) fn json_answer(call: &str, value: &Value) -> (String, (u16, Vec<u8>)) {
    (call.to_owned(), (200, serde_json::to_vec(value).unwrap()))
}

/// Makes `git rev-list --first-parent` of `main` in `world` answer each
/// commit of `line`: each commit that `main` pointed at.
pub(crate) fn main_line(world: &mut World, line: &[&str]) {
    let listed: String = line.iter().map(|commit| format!("{commit}\n")).collect();
    world.process(move |invocation| {
        let command = &invocation.command;
        let lists = command.program == "git"
            && command.arguments.first().map(String::as_str) == Some("rev-list");
        lists.then(|| Behaviour::exit(0).stdout(listed.clone()))
    });
}

pub(crate) fn commit() -> Commit {
    "3e1f0c2aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa".parse().unwrap()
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

/// The workflows of the repository at `/work/acme` in `world`.
pub(crate) fn checks(world: &mut World, config: &Config) -> Vec<ForgeFile> {
    let forge = GitHub::new(Path::new("/work/acme"));
    world
        .run(async |sys| forge.checks(sys, config, &[]))
        .finished()
        .unwrap()
        .unwrap()
}

pub(crate) fn acme() -> Config {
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

/// The workflow `text` as JSON, read as GitHub reads its YAML.
pub(crate) fn parsed(text: &str) -> Value {
    let documents = Yaml::load_from_str(text).expect("a workflow is YAML");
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
