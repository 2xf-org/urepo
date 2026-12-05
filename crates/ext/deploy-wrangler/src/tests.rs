//! The questions `build` and `run`, in a simulated world.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use urepo_api::{Build, ProjectPlace};
use urepo_sys::sim::{Behaviour, World};

use super::*;

/// Each program that a simulated world started, with its arguments and
/// folder.
type Started = Arc<Mutex<Vec<(String, Vec<String>, PathBuf)>>>;

/// Tasks that answer each request with one outcome, and keep the requests.
struct Answering {
    outcome: TaskOutcome,
    asked: Mutex<Vec<TaskName>>,
}

impl Tasks for Answering {
    fn run<'a>(
        &'a self,
        task: &'a TaskName,
    ) -> BoxFuture<'a, Result<TaskOutcome, urepo_api::TasksError>> {
        Box::pin(async move {
            self.asked
                .lock()
                .expect("no test panics while it holds the lock")
                .push(task.clone());
            Ok(self.outcome.clone())
        })
    }

    fn install<'a>(
        &'a self,
        _project: &'a str,
    ) -> BoxFuture<'a, Result<(), urepo_api::TasksError>> {
        Box::pin(async { Ok(()) })
    }
}

fn place() -> ProjectPlace {
    ProjectPlace {
        name: "c".to_owned(),
        path: "c".to_owned(),
        settings: std::collections::BTreeMap::new(),
    }
}

fn world() -> World {
    let mut world = World::new(3);
    world.files_mut().write(
        "/work/acme/c/wrangler.jsonc",
        include_str!("../../../../examples/acme/c/wrangler.jsonc"),
    );
    world
}

fn build_question() -> BuildQuestion {
    BuildQuestion {
        root: PathBuf::from("/work/acme"),
        context: PathBuf::from("/work/acme"),
        project: place(),
        commit: "3e1f0c2".parse().unwrap(),
        environment: None,
        registry: None,
    }
}

#[test]
fn a_build_runs_the_build_task_and_keeps_the_assets() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/acme/c/dist/index.html", "<h1>");
    let tasks = Answering {
        outcome: TaskOutcome::Cached,
        asked: Mutex::new(Vec::new()),
    };
    let question = build_question();
    let answer = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(answer.keep, ["c/dist"]);
    let asked = tasks.asked.lock().unwrap();
    assert_eq!(asked[0].to_string(), "c:build");
}

#[test]
fn a_build_task_that_does_not_write_the_assets_names_the_fix() {
    let mut world = world();
    let tasks = Answering {
        outcome: TaskOutcome::Cached,
        asked: Mutex::new(Vec::new()),
    };
    let question = build_question();
    let error = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "c:build wrote no c/dist, the assets.directory of the wrangler config\n  fix: add outputs = [\"dist\"] to [project.c.task.build] in urepo.toml"
    );
}

#[test]
fn a_build_whose_task_fails_says_so() {
    let mut world = world();
    let tasks = Answering {
        outcome: TaskOutcome::Failed {
            output: "vite: not found".to_owned(),
        },
        asked: Mutex::new(Vec::new()),
    };
    let question = build_question();
    let error = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "c:build failed:\nvite: not found\n  fix: urepo run c:build, and correct what fails"
    );
}

fn run_question() -> RunQuestion {
    RunQuestion {
        root: PathBuf::from("/work/acme"),
        context: PathBuf::from("/work/acme"),
        project: place(),
        environment: "qa".to_owned(),
        from: Some("8d2c7f0".parse().unwrap()),
        build: Build {
            project: "c".to_owned(),
            commit: "3e1f0c2aa".parse().unwrap(),
            digest: "5b0e".to_owned(),
            keep: vec!["c/dist".to_owned()],
            image: None,
        },
        files: PathBuf::from("/home/user/.urepo/cache/builds/5b0e"),
    }
}

#[test]
fn a_run_deploys_the_kept_files_to_the_worker_of_the_environment() {
    let mut world = world();
    let seen: Started = Arc::default();
    let kept = Arc::clone(&seen);
    world.process(move |invocation| {
        let command = invocation.command;
        kept.lock().unwrap().push((
            command.program.clone(),
            command.arguments.clone(),
            command.folder.clone(),
        ));
        Some(Behaviour::exit(0))
    });
    let question = run_question();
    world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(
        seen[0],
        (
            "wrangler".to_owned(),
            [
                "deploy",
                "--env",
                "qa",
                "--assets",
                "/home/user/.urepo/cache/builds/5b0e/c/dist",
                "--message",
                "urepo deploys 3e1f0c2",
            ]
            .map(str::to_owned)
            .to_vec(),
            PathBuf::from("/work/acme/c"),
        )
    );
}

#[test]
fn a_run_that_fails_shows_what_wrangler_said() {
    let mut world = world();
    world.process(|_| Some(Behaviour::exit(1).stdout("Authentication error\n")));
    let question = run_question();
    let error = world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "wrangler deploy --env qa exited with status 1:\nAuthentication error\n  fix: correct what wrangler reports, then deploy again"
    );
}

/// A world whose config gives `qa` the host `qa.example.org`, and whose
/// `wrangler` succeeds.
fn world_with_a_host() -> World {
    let mut world = World::new(3);
    world.files_mut().write(
        "/work/acme/c/wrangler.jsonc",
        r#"{"assets": {"directory": "./dist"}, "env": {"qa": {"routes": [{"pattern": "qa.example.org", "custom_domain": true}]}}}"#,
    );
    world.process(|_| Some(Behaviour::exit(0)));
    world
}

/// A simulated host that fails its first `failures` requests, and counts
/// them all.
fn serve(world: &mut World, failures: usize) -> Arc<Mutex<usize>> {
    let asked: Arc<Mutex<usize>> = Arc::default();
    let counted = Arc::clone(&asked);
    world.serve(
        "https://qa.example.org",
        move |_: &Request, _: urepo_sys::Timestamp| {
            let mut asked = counted.lock().unwrap();
            *asked += 1;
            urepo_sys::Response {
                status: if *asked > failures { 200 } else { 503 },
                headers: Vec::new(),
                body: Vec::new(),
            }
        },
    );
    asked
}

#[test]
fn a_run_waits_until_the_host_of_the_environment_answers() {
    let mut world = world_with_a_host();
    let asked = serve(&mut world, 2);
    let question = run_question();
    world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(*asked.lock().unwrap(), 3);
}

#[test]
fn a_run_fails_when_the_host_never_answers() {
    let mut world = world_with_a_host();
    serve(&mut world, usize::MAX);
    let question = run_question();
    let error = world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "qa does not answer at https://qa.example.org/ after the deploy: status 503\n  fix: check the routes of qa in the wrangler config, then deploy again"
    );
}

#[test]
fn a_run_uses_the_wrangler_that_npm_installed() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/acme/node_modules/.bin/wrangler", "#!/bin/sh\n");
    let seen: Started = Arc::default();
    let kept = Arc::clone(&seen);
    world.process(move |invocation| {
        let command = invocation.command;
        kept.lock().unwrap().push((
            command.program.clone(),
            command.arguments.clone(),
            command.folder.clone(),
        ));
        Some(Behaviour::exit(0))
    });
    let question = run_question();
    world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        seen.lock().unwrap()[0].0,
        "/work/acme/node_modules/.bin/wrangler"
    );
}
