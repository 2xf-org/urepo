//! The questions `build` and `run`, in a simulated world with a simulated
//! Railway.

use std::collections::{BTreeMap, VecDeque};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use urepo_api::{
    Build, BuildQuestion, Deploy, ProjectPlace, RunQuestion, TaskName, TaskOutcome, Tasks,
    TasksError,
};
use urepo_sys::sim::{Behaviour, World};
use urepo_sys::{BoxFuture, Request, Response, Timestamp};

use super::Railway;

/// The address of the simulated Railway.
const API: &str = "https://railway.test/graphql";

/// The image of the build that the run questions deploy.
const IMAGE: &str = "ghcr.io/acme/acme/a@sha256:5b0e";

/// Tasks that a Railway build never asks for.
struct NoTasks;

impl Tasks for NoTasks {
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>> {
        panic!("a Railway build runs no task, and it asked for {task}")
    }

    fn install<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), TasksError>> {
        panic!("a Railway build installs nothing, and it asked for {project}")
    }
}

/// A simulated Railway: one project with services, in the environment of
/// the token `token-dev`.
struct Simulated {
    /// The services, as `(id, name)`.
    services: Vec<(String, String)>,
    /// The statuses that the deploy answers, one for each question; the
    /// last one stays.
    statuses: VecDeque<String>,
    /// The image of each service.
    images: BTreeMap<String, String>,
    /// The newest deploy, with its service.
    latest: Option<(String, String)>,
    /// The first field of each query, in the order they came.
    asked: Vec<String>,
    /// The settings of each patch.
    patches: Vec<Value>,
    /// Whether a deploy was stopped or removed.
    stopped: bool,
}

impl Simulated {
    fn new(statuses: &[&str]) -> Self {
        Self {
            services: vec![
                ("s-a".to_owned(), "a".to_owned()),
                ("s-api".to_owned(), "acme-api".to_owned()),
            ],
            statuses: statuses.iter().map(|status| (*status).to_owned()).collect(),
            images: BTreeMap::new(),
            latest: None,
            asked: Vec::new(),
            patches: Vec::new(),
            stopped: false,
        }
    }

    fn data(&mut self, query: &str, variables: &Value) -> Value {
        let field = query
            .split_once('{')
            .map_or("", |(_, rest)| rest)
            .trim_start()
            .split(|character: char| !character.is_ascii_alphanumeric())
            .next()
            .unwrap_or_default()
            .to_owned();
        self.asked.push(field.clone());
        match field.as_str() {
            "projectToken" => json!({ "projectToken": {
                "projectId": "p-acme", "environmentId": "e-dev", "environment": { "name": "development" }
            }}),
            "project" => {
                let edges: Vec<Value> = self
                    .services
                    .iter()
                    .map(|(id, name)| json!({ "node": { "id": id, "name": name } }))
                    .collect();
                json!({ "project": { "services": { "edges": edges } } })
            }
            "serviceInstance" => {
                let service = variables["s"].as_str().unwrap_or_default();
                let latest = self
                    .latest
                    .as_ref()
                    .filter(|(_, of)| of == service)
                    .map(|(id, _)| json!({ "id": id, "status": self.statuses.back() }));
                json!({ "serviceInstance": {
                    "healthcheckTimeout": 60,
                    "source": { "image": self.images.get(service) },
                    "latestDeployment": latest,
                }})
            }
            "environmentPatchCommit" => {
                for (service, settings) in variables["p"]["services"].as_object().unwrap() {
                    let image = settings["source"]["image"].as_str().unwrap();
                    self.images.insert(service.clone(), image.to_owned());
                    self.patches.push(settings.clone());
                }
                json!({ "environmentPatchCommit": "c-1" })
            }
            "serviceInstanceDeployV2" => {
                let service = variables["s"].as_str().unwrap().to_owned();
                self.latest = Some(("d-1".to_owned(), service));
                json!({ "serviceInstanceDeployV2": "d-1" })
            }
            "deployment" => {
                let status = if self.statuses.len() > 1 {
                    self.statuses.pop_front()
                } else {
                    self.statuses.front().cloned()
                };
                json!({ "deployment": { "status": status } })
            }
            "buildLogs" => json!({
                "buildLogs": [{ "message": "pulling ghcr.io/acme/acme/a" }],
                "deploymentLogs": [{ "message": "healthcheck failed on /healthz" }],
            }),
            _ => {
                self.stopped = true;
                Value::Null
            }
        }
    }
}

impl urepo_sys::sim::Service for Simulated {
    fn answer(&mut self, request: &Request, _at: Timestamp) -> Response {
        let respond = |status: u16, body: Value| Response {
            status,
            headers: Vec::new(),
            body: body.to_string().into_bytes(),
        };
        if request.header("Project-Access-Token") != Some("token-dev") {
            return respond(
                200,
                json!({ "errors": [{ "message": "Not Authorized" }], "data": null }),
            );
        }
        let body: Value = serde_json::from_slice(&request.body).unwrap();
        let data = self.data(body["query"].as_str().unwrap(), &body["variables"]);
        respond(200, json!({ "data": data }))
    }
}

fn place(settings: &[(&str, &str)]) -> ProjectPlace {
    ProjectPlace {
        name: "a".to_owned(),
        path: "a".to_owned(),
        settings: settings
            .iter()
            .map(|(key, value)| ((*key).to_owned(), (*value).to_owned()))
            .collect(),
        outputs: BTreeMap::new(),
        secrets: Vec::new(),
    }
}

fn run_question(settings: &[(&str, &str)]) -> RunQuestion {
    RunQuestion {
        root: PathBuf::from("/work/acme"),
        context: PathBuf::from("/work/acme"),
        project: place(settings),
        environment: "dev".to_owned(),
        from: Some("8d2c7f0".parse().unwrap()),
        build: Build {
            project: "a".to_owned(),
            commit: "7b9d4a5".parse().unwrap(),
            digest: "sha256:5b0e".to_owned(),
            keep: Vec::new(),
            image: Some(IMAGE.to_owned()),
        },
        files: PathBuf::from("/home/user/.urepo/cache/builds/sha256:5b0e"),
    }
}

/// A world with the token of `dev` and a simulated Railway whose deploy
/// answers `statuses`.
fn railway(statuses: &[&str]) -> World {
    let mut world = World::new(5);
    world.set_variable("RAILWAY_TOKEN", "token-dev");
    world.set_variable("RAILWAY_API_URL", API);
    world.serve(API, Simulated::new(statuses));
    world
}

fn simulated(world: &mut World) -> &mut Simulated {
    world.service_mut::<Simulated>(API).unwrap()
}

#[test]
fn a_run_sets_the_image_deploys_it_and_waits_until_railway_reports_it_healthy() {
    let mut world = railway(&["QUEUED", "DEPLOYING", "DEPLOYING", "SUCCESS"]);
    let question = run_question(&[]);
    world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    let railway = simulated(&mut world);
    assert_eq!(railway.images.get("s-a").map(String::as_str), Some(IMAGE));
    assert_eq!(
        railway.asked,
        [
            "projectToken",
            "project",
            "serviceInstance",
            "environmentPatchCommit",
            "serviceInstanceDeployV2",
            "deployment",
            "deployment",
            "deployment",
            "deployment",
            "serviceInstance",
        ]
    );
    assert_eq!(
        railway.patches,
        [json!({ "source": { "image": IMAGE } })],
        "no credentials without RAILWAY_REGISTRY_TOKEN"
    );
}

#[test]
fn a_run_finds_the_service_that_the_file_names() {
    let mut world = railway(&["SUCCESS"]);
    let question = run_question(&[("service", "acme-api")]);
    world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    let railway = simulated(&mut world);
    assert_eq!(railway.images.get("s-api").map(String::as_str), Some(IMAGE));
    assert_eq!(railway.images.get("s-a"), None);
}

#[test]
fn a_service_that_railway_does_not_have_names_the_ones_it_has() {
    let mut world = railway(&["SUCCESS"]);
    let question = run_question(&[("service", "web")]);
    let error = world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the Railway project of dev has no service web; it has a, acme-api\n  fix: add service = \"<name>\" to [project.a.deploy] in urepo.toml, with a name above"
    );
    assert!(simulated(&mut world).images.is_empty());
}

#[test]
fn a_private_image_gets_the_credentials_of_the_environment() {
    let mut world = railway(&["SUCCESS"]);
    world.set_variable("RAILWAY_REGISTRY_TOKEN", "read-packages");
    let question = run_question(&[]);
    world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        simulated(&mut world).patches[0]["deploy"],
        json!({ "registryCredentials": { "username": "acme", "password": "read-packages" } })
    );
}

#[test]
fn a_failed_deploy_shows_the_logs_of_railway() {
    let mut world = railway(&["DEPLOYING", "FAILED"]);
    let question = run_question(&[]);
    let error = world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the deploy of a in the Railway environment development ended as FAILED:\npulling ghcr.io/acme/acme/a\nhealthcheck failed on /healthz\n  fix: correct what the logs show, then deploy again"
    );
}

#[test]
fn a_deploy_that_never_finishes_fails_and_is_not_stopped() {
    let mut world = railway(&["DEPLOYING"]);
    let question = run_question(&[]);
    let error = world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Railway did not finish the deploy of a in the Railway environment development in 180 seconds, and urepo does not stop it; the last answer was DEPLOYING\n  fix: look at the deploy in Railway, then deploy again"
    );
    assert!(!simulated(&mut world).stopped);
}

#[test]
fn a_run_without_a_token_names_the_secret() {
    let mut world = World::new(1);
    let question = run_question(&[]);
    let error = world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "RAILWAY_TOKEN is not set, so urepo cannot reach Railway for dev\n  fix: add the secret RAILWAY_TOKEN, a project token of the Railway environment, to the environment dev of the forge"
    );
}

#[test]
fn a_token_that_is_not_a_project_token_names_the_fix() {
    let mut world = railway(&["SUCCESS"]);
    world.set_variable("RAILWAY_TOKEN", "an-account-token");
    let question = run_question(&[]);
    let error = world
        .run(async |sys| Railway.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "Railway does not take RAILWAY_TOKEN of the environment dev as a project token\n  fix: make a project token in the Railway environment, and set it as the secret RAILWAY_TOKEN of the environment dev of the forge"
    );
}

#[test]
fn a_run_passes_only_when_railway_reports_the_deploy_healthy() {
    const STATUSES: [&str; 9] = [
        "INITIALIZING",
        "QUEUED",
        "WAITING",
        "BUILDING",
        "DEPLOYING",
        "SUCCESS",
        "FAILED",
        "CRASHED",
        "REMOVED",
    ];
    urepo_sys::sim::check(|world| {
        let mut draw = world.seed().wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
        let mut next = |below: u64| {
            draw ^= draw << 13;
            draw ^= draw >> 7;
            draw ^= draw << 17;
            usize::try_from(draw % below).unwrap()
        };
        let waits = next(6);
        let mut statuses: Vec<&str> = (0..waits).map(|_| STATUSES[next(5)]).collect();
        let end = STATUSES[5 + next(4)];
        statuses.push(end);
        world.set_variable("RAILWAY_TOKEN", "token-dev");
        world.set_variable("RAILWAY_API_URL", API);
        world.serve(API, Simulated::new(&statuses));
        let question = run_question(&[]);
        let answer = world
            .run(async |sys| Railway.run(sys, &question).await)
            .finished()
            .unwrap();
        assert_eq!(answer.is_ok(), end == "SUCCESS", "{statuses:?}: {answer:?}");
        let railway = simulated(world);
        assert!(!railway.stopped, "urepo never stops a deploy");
        let asked = railway
            .asked
            .iter()
            .filter(|field| *field == "deployment")
            .count();
        assert_eq!(asked, statuses.len(), "it asks until Railway finishes");
    });
}

/// Each docker command that a simulated world started.
type Started = Arc<Mutex<Vec<(Vec<String>, Vec<u8>)>>>;

/// A world whose docker pushes each image and says that its digest is
/// `sha256:9f2c`.
fn docker(world: &mut World) -> Started {
    let started: Started = Arc::default();
    let kept = Arc::clone(&started);
    world.process(move |invocation| {
        let command = invocation.command;
        assert_eq!(command.program, "docker");
        let input = match &command.input {
            urepo_sys::Input::Bytes(bytes) => bytes.clone(),
            _ => Vec::new(),
        };
        kept.lock()
            .unwrap()
            .push((command.arguments.clone(), input));
        let metadata = command
            .arguments
            .iter()
            .skip_while(|argument| *argument != "--metadata-file")
            .nth(1)
            .cloned();
        Some(match metadata {
            Some(path) => Behaviour::exit(0).writes(
                path,
                r#"{"containerimage.digest": "sha256:9f2c", "image.name": "x"}"#,
            ),
            None => Behaviour::exit(0),
        })
    });
    started
}

fn build_question(settings: &[(&str, &str)], registry: Option<&str>) -> BuildQuestion {
    BuildQuestion {
        root: PathBuf::from("/work/acme"),
        context: PathBuf::from("/context"),
        project: place(settings),
        commit: "7b9d4a5".parse().unwrap(),
        environment: None,
        registry: registry.map(str::to_owned),
        registry_login: None,
    }
}

#[test]
fn a_build_pushes_one_image_from_the_context_and_answers_with_its_digest() {
    let mut world = World::new(2);
    world.set_variable("TMPDIR", "/tmp/job");
    let started = docker(&mut world);
    let question = build_question(&[], Some("ghcr.io/acme/acme/a"));
    let answer = world
        .run(async |sys| Railway.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.image.as_deref(),
        Some("ghcr.io/acme/acme/a@sha256:9f2c")
    );
    assert!(answer.keep.is_empty());
    let started = started.lock().unwrap();
    let [(arguments, _)] = started.as_slice() else {
        panic!("one docker command, and no login without a token: {started:?}");
    };
    let metadata = arguments[10].clone();
    assert!(metadata.starts_with("/tmp/job/urepo-image-"), "{metadata}");
    assert_eq!(
        *arguments,
        [
            "buildx",
            "build",
            "--platform",
            "linux/amd64",
            "--file",
            "/context/a/Dockerfile",
            "--tag",
            "ghcr.io/acme/acme/a:7b9d4a5",
            "--push",
            "--metadata-file",
            &metadata,
            "/context",
        ]
    );
    drop(started);
    assert!(
        world.files().read(&metadata).is_none(),
        "the build leaves no file behind"
    );
}

#[test]
fn a_build_in_a_forge_job_logs_in_to_the_registry_of_the_forge() {
    let mut world = World::new(2);
    world.set_variable("GITHUB_TOKEN", "job-token");
    let started = docker(&mut world);
    let mut question = build_question(&[], Some("ghcr.io/acme/acme/a"));
    question.registry_login = Some(urepo_api::RegistryLogin {
        host: "ghcr.io".to_owned(),
        user: "mara".to_owned(),
        password: "GITHUB_TOKEN".to_owned(),
    });
    world
        .run(async |sys| Railway.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap();
    let started = started.lock().unwrap();
    assert_eq!(
        started[0],
        (
            ["login", "ghcr.io", "--username", "mara", "--password-stdin"]
                .map(str::to_owned)
                .to_vec(),
            b"job-token".to_vec()
        )
    );
    assert_eq!(started[1].0[0], "buildx");
}

#[test]
fn docker_gets_no_token_and_no_secret_of_the_job() {
    let mut world = World::new(2);
    for (name, value) in [
        ("GITHUB_TOKEN", "job-token"),
        ("RAILWAY_TOKEN", "token-dev"),
        ("CLOUDFLARE_API_TOKEN", "another-project"),
        ("PATH", "/bin"),
        ("DOCKER_HOST", "unix:///docker.sock"),
    ] {
        world.set_variable(name, value);
    }
    let seen: Arc<Mutex<Vec<Vec<String>>>> = Arc::default();
    let kept = Arc::clone(&seen);
    world.process(move |invocation| {
        let command = invocation.command;
        kept.lock()
            .unwrap()
            .push(command.variables.keys().cloned().collect());
        let metadata = command
            .arguments
            .iter()
            .skip_while(|argument| *argument != "--metadata-file")
            .nth(1)
            .cloned();
        Some(match metadata {
            Some(path) => {
                Behaviour::exit(0).writes(path, r#"{"containerimage.digest": "sha256:9f2c"}"#)
            }
            None => Behaviour::exit(0),
        })
    });
    let mut question = build_question(&[], Some("ghcr.io/acme/acme/a"));
    question.registry_login = Some(urepo_api::RegistryLogin {
        host: "ghcr.io".to_owned(),
        user: "mara".to_owned(),
        password: "GITHUB_TOKEN".to_owned(),
    });
    world
        .run(async |sys| Railway.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2, "a login and a build");
    for names in seen.iter() {
        assert_eq!(*names, ["DOCKER_HOST", "PATH"]);
    }
}

#[test]
fn the_file_can_name_the_image_and_the_dockerfile() {
    let mut world = World::new(2);
    world.set_variable("GITHUB_TOKEN", "job-token");
    let started = docker(&mut world);
    let question = build_question(
        &[
            ("image", "registry.example.org/a"),
            ("dockerfile", "deploy/Dockerfile"),
        ],
        Some("ghcr.io/acme/acme/a"),
    );
    let answer = world
        .run(async |sys| Railway.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.image.as_deref(),
        Some("registry.example.org/a@sha256:9f2c")
    );
    let started = started.lock().unwrap();
    assert_eq!(started.len(), 1, "no login to a registry of the file");
    assert_eq!(started[0].0[5], "/context/a/deploy/Dockerfile");
    assert_eq!(started[0].0[7], "registry.example.org/a:7b9d4a5");
}

#[test]
fn a_build_with_no_registry_names_the_key_image() {
    let mut world = World::new(2);
    docker(&mut world);
    let question = build_question(&[], None);
    let error = world
        .run(async |sys| Railway.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the forge gives no registry for the image of a\n  fix: add image = \"<registry>/<owner>/a\" to [project.a.deploy] in urepo.toml"
    );
}

#[test]
fn a_build_that_docker_fails_shows_what_docker_said() {
    let mut world = World::new(2);
    world.process(|_| {
        Some(Behaviour::exit(1).stderr("ERROR: failed to solve: Dockerfile not found\n"))
    });
    let question = build_question(&[], Some("ghcr.io/acme/acme/a"));
    let error = world
        .run(async |sys| Railway.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "docker could not build or push ghcr.io/acme/acme/a:7b9d4a5:\nERROR: failed to solve: Dockerfile not found\n  fix: correct what docker reports, then deploy again"
    );
}

#[test]
fn it_reads_three_keys_of_the_file() {
    assert_eq!(Railway.settings(), ["service", "image", "dockerfile"]);
    assert_eq!(Railway.name(), "railway");
}
