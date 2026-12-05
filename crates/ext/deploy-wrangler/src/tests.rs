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
        outputs: [("build".to_owned(), vec!["dist".to_owned()])].into(),
        secrets: Vec::new(),
    }
}

/// The wrangler config of `c` in the example.
const CONFIG: &str = include_str!("../../../../examples/acme/c/wrangler.jsonc");

/// A world with the config of `c` in the checkout at `/work/acme`, and in
/// `{context}` of the build at `/work/build`.
fn world() -> World {
    let mut world = World::new(3);
    world
        .files_mut()
        .write("/work/acme/c/wrangler.jsonc", CONFIG);
    world
        .files_mut()
        .write("/work/build/c/wrangler.jsonc", CONFIG);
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
        registry_login: None,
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
        "c:build wrote no c/dist, the assets.directory of the wrangler config\n  fix: make c:build write c/dist, or set assets.directory in the wrangler config of c to what c:build writes"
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
        context: PathBuf::from("/work/build"),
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
            PathBuf::from("/work/build/c"),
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
        "/work/build/c/wrangler.jsonc",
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
        move |_: &urepo_sys::Request, _: urepo_sys::Timestamp| {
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
fn a_run_uses_the_wrangler_that_npm_installed_in_the_folder_of_the_build() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/acme/node_modules/.bin/wrangler", "#!/bin/sh\n");
    world
        .files_mut()
        .write("/work/build/node_modules/.bin/wrangler", "#!/bin/sh\n");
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
        "/work/build/node_modules/.bin/wrangler",
        "never the wrangler of the checkout"
    );
}

#[test]
fn a_build_for_one_environment_keeps_the_files_of_the_build_task() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/acme/c/dist/index.html", "<h1>");
    let tasks = Answering {
        outcome: TaskOutcome::Ran,
        asked: Mutex::new(Vec::new()),
    };
    let question = BuildQuestion {
        environment: Some("qa".to_owned()),
        ..build_question()
    };
    let answer = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(answer.keep, ["c/dist"]);
    let asked = tasks.asked.lock().unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].to_string(), "c:build");
}

#[test]
fn a_run_gives_wrangler_its_named_secrets_and_no_other_variable() {
    let mut world = world();
    world.set_variable("PATH", "/usr/bin");
    world.set_variable("CLOUDFLARE_API_TOKEN", "cf");
    world.set_variable("CLOUDFLARE_ACCOUNT_ID", "acme");
    world.set_variable("WRANGLER_LOG", "debug");
    world.set_variable("GITHUB_TOKEN", "gh");
    world.set_variable("RAILWAY_TOKEN", "rw");
    world.set_variable("PULUMI_CONFIG_PASSPHRASE", "pp");
    let seen: Arc<Mutex<Vec<String>>> = Arc::default();
    let kept = Arc::clone(&seen);
    world.process(move |invocation| {
        kept.lock()
            .unwrap()
            .extend(invocation.command.variables.keys().cloned());
        Some(Behaviour::exit(0))
    });
    let question = run_question();
    world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        *seen.lock().unwrap(),
        ["CLOUDFLARE_ACCOUNT_ID", "CLOUDFLARE_API_TOKEN", "PATH"]
    );
}

#[test]
fn a_run_with_no_wrangler_names_the_fix() {
    let mut world = world();
    let question = run_question();
    let error = world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        error
            .to_string()
            .ends_with("fix: add wrangler to the devDependencies of c/package.json"),
        "{error}"
    );
}

#[test]
fn verify_asks_each_host_of_the_environment_one_time() {
    let mut world = world_with_a_host();
    let asked = serve(&mut world, 0);
    let question = run_question();
    world
        .run(async |sys| Wrangler.verify(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(*asked.lock().unwrap(), 1);
}

#[test]
fn verify_fails_when_a_host_does_not_answer() {
    let mut world = world_with_a_host();
    let asked = serve(&mut world, 1);
    let question = run_question();
    let error = world
        .run(async |sys| Wrangler.verify(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(*asked.lock().unwrap(), 1);
    assert!(
        error.to_string().starts_with("qa does not answer"),
        "{error}"
    );
}

#[test]
fn preview_runs_a_dry_run_and_shows_what_wrangler_prints() {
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
        Some(Behaviour::exit(0).stdout("Total Upload: 0.31 KiB\n--dry-run: exiting now.\n"))
    });
    let question = run_question();
    let answer = world
        .run(async |sys| Wrangler.preview(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(answer, "Total Upload: 0.31 KiB\n--dry-run: exiting now.");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 1);
    assert_eq!(seen[0].1.last().map(String::as_str), Some("--dry-run"));
}

/// Over many seeds, a run starts `wrangler` one time, and never a build.
#[test]
fn a_run_starts_wrangler_one_time_over_many_seeds() {
    for seed in 0..64 {
        let mut world = World::new(seed);
        world
            .files_mut()
            .write("/work/build/c/wrangler.jsonc", CONFIG);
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
        assert_eq!(seen.len(), 1, "seed {seed}");
        assert_eq!(seen[0].1[..3], ["deploy", "--env", "qa"], "seed {seed}");
    }
}

#[test]
fn a_run_takes_the_config_of_the_build_and_not_of_the_checkout() {
    let mut world = World::new(3);
    world.files_mut().write(
        "/work/build/c/wrangler.jsonc",
        r#"{"assets": {"directory": "./dist"}, "env": {"qa": {"routes": [{"pattern": "qa.example.org", "custom_domain": true}]}}}"#,
    );
    world.files_mut().write(
        "/work/acme/c/wrangler.jsonc",
        r#"{"assets": {"directory": "./dist"}, "env": {"qa": {"routes": [{"pattern": "new.example.org", "custom_domain": true}]}}}"#,
    );
    let asked = serve(&mut world, 0);
    let folders: Arc<Mutex<Vec<PathBuf>>> = Arc::default();
    let kept = Arc::clone(&folders);
    world.process(move |invocation| {
        kept.lock().unwrap().push(invocation.command.folder.clone());
        Some(Behaviour::exit(0))
    });
    let question = run_question();
    world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(*folders.lock().unwrap(), [PathBuf::from("/work/build/c")]);
    assert_eq!(*asked.lock().unwrap(), 1);
}

#[test]
fn a_run_without_the_config_in_the_build_is_refused() {
    let mut world = World::new(3);
    world
        .files_mut()
        .write("/work/acme/c/wrangler.jsonc", CONFIG);
    world.process(|_| Some(Behaviour::exit(0)));
    let question = run_question();
    let error = world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        error.to_string().starts_with("c has no wrangler config"),
        "{error}"
    );
}

/// Over a link at the assets folder, and at the folder of the project, a
/// build refuses to keep files from outside the repository.
#[test]
fn a_build_refuses_assets_behind_a_symbolic_link() {
    for link in ["/work/acme/c/dist", "/work/acme/c"] {
        let mut world = World::new(3);
        world.files_mut().write("/outside/wrangler.jsonc", CONFIG);
        world.files_mut().write("/outside/dist/index.html", "<h1>");
        if link == "/work/acme/c/dist" {
            world
                .files_mut()
                .write("/work/acme/c/wrangler.jsonc", CONFIG);
            world.files_mut().link("/outside/dist", link);
        } else {
            world.files_mut().link("/outside", link);
        }
        let tasks = Answering {
            outcome: TaskOutcome::Ran,
            asked: Mutex::new(Vec::new()),
        };
        let question = build_question();
        let error = world
            .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
            .finished()
            .unwrap()
            .unwrap_err();
        assert!(
            error.to_string().contains("symbolic link"),
            "{link}: {error}"
        );
    }
}

#[test]
fn a_build_refuses_assets_that_are_not_an_output_of_the_build_task() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/acme/c/dist/index.html", "<h1>");
    let tasks = Answering {
        outcome: TaskOutcome::Cached,
        asked: Mutex::new(Vec::new()),
    };
    let mut question = build_question();
    question.project.outputs = [("build".to_owned(), vec!["build".to_owned()])].into();
    let error = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "c:build does not name c/dist, the assets.directory of the wrangler config, in its outputs\n  fix: add outputs = [\"dist\"] to [project.c.task.build] in urepo.toml"
    );
    assert!(tasks.asked.lock().unwrap().is_empty());
}

#[test]
fn a_build_keeps_assets_that_lie_in_an_output() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/acme/c/dist/index.html", "<h1>");
    let tasks = Answering {
        outcome: TaskOutcome::Ran,
        asked: Mutex::new(Vec::new()),
    };
    let mut question = build_question();
    question.project.outputs = [("build".to_owned(), vec!["./dist/".to_owned()])].into();
    let answer = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(answer.keep, ["c/dist"]);
}

#[test]
fn every_error_of_a_run_names_its_fix() {
    let mut world = World::new(3);
    world.files_mut().write("/work/build/c/wrangler.jsonc", "{");
    let question = run_question();
    let error = world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(error.to_string().contains("\n  fix: "), "{error}");
}

/// A Worker with a script: the build keeps the script that `main` names,
/// which must lie in an output of the build task, and `run` deploys it
/// with no assets.
#[test]
fn a_worker_with_a_script_keeps_its_script_and_deploys_it() {
    let worker = r#"{"main": "./dist/worker.js", "env": {"qa": {}}}"#;
    let mut world = World::new(3);
    world
        .files_mut()
        .write("/work/acme/c/wrangler.json", worker);
    world
        .files_mut()
        .write("/work/build/c/wrangler.json", worker);
    world
        .files_mut()
        .write("/work/acme/c/dist/worker.js", "export default {}");
    let tasks = Answering {
        outcome: TaskOutcome::Ran,
        asked: Mutex::new(Vec::new()),
    };
    let question = build_question();
    let answer = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(answer.keep, ["c/dist/worker.js"]);
    let seen: Started = Arc::default();
    let kept = Arc::clone(&seen);
    world.process(move |invocation| {
        kept.lock().unwrap().push((
            invocation.command.program.clone(),
            invocation.command.arguments.clone(),
            invocation.command.folder.clone(),
        ));
        Some(Behaviour::exit(0))
    });
    let mut question = run_question();
    question.build.keep = answer.keep;
    world
        .run(async |sys| Wrangler.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        seen.lock().unwrap()[0].1,
        [
            "deploy",
            "--env",
            "qa",
            "--message",
            "urepo deploys 3e1f0c2"
        ]
    );
    let mut question = build_question();
    question.project.outputs.clear();
    let refused = world
        .run(async |sys| Wrangler.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        refused.to_string(),
        "c:build does not name c/dist/worker.js, the main of the wrangler config, in its outputs\n  fix: add outputs = [\"dist\"] to [project.c.task.build] in urepo.toml"
    );
}
