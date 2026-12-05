//! The questions `build`, `run`, and `preview`, in a simulated world.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use urepo_api::{Build, ProjectPlace, TaskName, TaskOutcome, TasksError};
use urepo_sys::sim::{self, Behaviour, World};

use super::*;

/// The commit of the build, as git prints it.
const COMMIT: &str = "3e1f0c2a9d4b7e1f0c2a9d4b7e1f0c2a9d4b7e1f";

/// What the stand-in prints for `pulumi preview`.
const PREVIEW: &str = "Previewing update (qa)\n\n     Type                Name   Plan\n ~   cloudflare:Record   www    update\n\nResources:\n    ~ 1 to update\n    2 unchanged\n";

/// One program that a simulated world started: its program, its arguments,
/// and its folder.
type Call = (String, Vec<String>, PathBuf);

/// The calls of a simulated world, in order.
type Calls = Arc<Mutex<Vec<Call>>>;

/// Tasks that a build of Pulumi must not ask for.
struct NoTasks;

impl Tasks for NoTasks {
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>> {
        panic!("the build of pulumi runs no task, and asked for {task}")
    }

    fn install<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), TasksError>> {
        panic!("the build of pulumi installs nothing, and asked for {project}")
    }
}

/// A world whose Pulumi program has the states `states`, and whose `pulumi
/// up` exits with `up`, with each call kept.
fn world(seed: u64, states: &'static str, up: i32) -> (World, Calls) {
    let mut world = World::new(seed);
    let calls: Calls = Arc::default();
    let kept = Arc::clone(&calls);
    world.process(move |invocation| {
        let command = invocation.command;
        kept.lock().unwrap().push((
            command.program.clone(),
            command.arguments.clone(),
            command.folder.clone(),
        ));
        let words: Vec<&str> = command.arguments.iter().map(String::as_str).collect();
        Some(match (command.program.as_str(), words.as_slice()) {
            ("pulumi", ["stack", "ls", ..]) => Behaviour::exit(0).stdout(states),
            ("pulumi", ["preview", ..]) => Behaviour::exit(0).stdout(PREVIEW),
            ("pulumi", ["up", ..]) if up != 0 => {
                Behaviour::exit(up).stderr("error: update failed\n")
            }
            _ => Behaviour::exit(0),
        })
    });
    (world, calls)
}

fn question() -> RunQuestion {
    RunQuestion {
        root: PathBuf::from("/work/acme"),
        context: PathBuf::from("/cache/builds/infra"),
        project: ProjectPlace {
            name: "infra".to_owned(),
            path: "infra".to_owned(),
            settings: BTreeMap::new(),
            outputs: BTreeMap::new(),
            secrets: vec!["DNS_TOKEN".to_owned()],
        },
        environment: "qa".to_owned(),
        from: Some("8d2c7f0".parse().unwrap()),
        build: Build {
            project: "infra".to_owned(),
            commit: COMMIT.parse().unwrap(),
            digest: String::new(),
            keep: Vec::new(),
            image: None,
        },
        files: PathBuf::from("/cache/builds/infra"),
    }
}

/// `pulumi` with `arguments` and `--non-interactive`, in the folder of the
/// project in `{context}` of the build.
fn pulumi_call(arguments: &[&str]) -> Call {
    (
        "pulumi".to_owned(),
        arguments
            .iter()
            .chain(&["--non-interactive"])
            .map(|word| (*word).to_owned())
            .collect(),
        PathBuf::from("/cache/builds/infra/infra"),
    )
}

/// Tasks that answer each run with `outcome`, and keep the tasks asked for.
struct BuildTasks {
    outcome: TaskOutcome,
    asked: Mutex<Vec<String>>,
}

impl Tasks for BuildTasks {
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>> {
        self.asked.lock().unwrap().push(task.to_string());
        let outcome = self.outcome.clone();
        Box::pin(async move { Ok(outcome) })
    }

    fn install<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), TasksError>> {
        panic!("the build of pulumi installs nothing, and asked for {project}")
    }
}

/// The question `build` for the project of [`question`], with `outputs`.
fn build_question(outputs: &[(&str, &[&str])]) -> BuildQuestion {
    let mut project = question().project;
    project.outputs = outputs
        .iter()
        .map(|(task, paths)| {
            (
                (*task).to_owned(),
                paths.iter().map(|path| (*path).to_owned()).collect(),
            )
        })
        .collect();
    BuildQuestion {
        root: PathBuf::from("/work/acme"),
        context: PathBuf::from("/work/acme"),
        project,
        commit: COMMIT.parse().unwrap(),
        environment: None,
        registry: Some("ghcr.io/acme/acme/infra".to_owned()),
        registry_login: None,
    }
}

#[test]
fn a_build_of_a_project_with_no_build_task_makes_nothing() {
    let mut world = World::new(1);
    let question = build_question(&[("test", &["coverage"])]);
    let answer = world
        .run(async |sys| Pulumi.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(answer, BuildAnswer::default());
}

#[test]
fn a_build_runs_the_build_task_and_keeps_its_outputs() {
    for outcome in [TaskOutcome::Ran, TaskOutcome::Cached] {
        let mut world = World::new(1);
        let question = build_question(&[("build", &["dist", "schema.json"])]);
        let tasks = BuildTasks {
            outcome,
            asked: Mutex::default(),
        };
        let answer = world
            .run(async |sys| Pulumi.build(sys, &question, &tasks).await)
            .finished()
            .unwrap()
            .unwrap();
        assert_eq!(answer.keep, ["infra/dist", "infra/schema.json"]);
        assert_eq!(answer.image, None);
        assert_eq!(*tasks.asked.lock().unwrap(), ["infra:build"]);
    }
}

#[test]
fn a_build_whose_build_task_fails_names_the_fix() {
    let mut world = World::new(1);
    let question = build_question(&[("build", &["dist"])]);
    let tasks = BuildTasks {
        outcome: TaskOutcome::Failed {
            output: "tsc: error".to_owned(),
        },
        asked: Mutex::default(),
    };
    let error = world
        .run(async |sys| Pulumi.build(sys, &question, &tasks).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "infra:build failed:\ntsc: error\n  fix: urepo run infra:build, and correct what fails"
    );
}

/// A run reads the kept outputs in the folder of the build: `pulumi` runs
/// in the project there, where the build put `dist`.
#[test]
fn a_run_reads_the_kept_outputs_in_the_folder_of_the_build() {
    let (mut world, calls) = world(1, "[]", 0);
    world
        .files_mut()
        .write("/cache/builds/infra/infra/dist/index.js", "built");
    let question = question();
    world
        .run(async |sys| Pulumi.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    let calls = calls.lock().unwrap();
    assert!(!calls.is_empty());
    for (_, _, folder) in calls.iter() {
        assert_eq!(folder, Path::new("/cache/builds/infra/infra"));
    }
    assert_eq!(
        world
            .files()
            .read("/cache/builds/infra/infra/dist/index.js"),
        Some(&b"built"[..])
    );
}

#[test]
fn a_run_selects_the_state_of_the_environment_and_runs_pulumi_up_with_refresh() {
    let (mut world, calls) = world(1, "[]", 0);
    let question = question();
    world
        .run(async |sys| Pulumi.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        [
            pulumi_call(&["install"]),
            pulumi_call(&["stack", "select", "qa", "--create"]),
            pulumi_call(&[
                "up",
                "-s",
                "qa",
                "--refresh",
                "--yes",
                "--skip-preview",
                "--message",
                "urepo deploys 3e1f0c2",
            ]),
        ]
    );
}

#[test]
fn pulumi_gets_only_the_secrets_that_it_and_the_project_name() {
    let mut world = World::new(1);
    for (name, value) in [
        ("PULUMI_BACKEND_URL", "s3://acme-pulumi"),
        ("PULUMI_CONFIG_PASSPHRASE", "acme-passphrase"),
        ("DNS_TOKEN", "dns"),
        ("GITHUB_TOKEN", "forge"),
        ("CLOUDFLARE_API_TOKEN", "another-project"),
        ("PATH", "/bin"),
    ] {
        world.set_variable(name, value);
    }
    let seen: Arc<Mutex<Vec<BTreeMap<String, String>>>> = Arc::default();
    let kept = Arc::clone(&seen);
    world.process(move |invocation| {
        kept.lock()
            .unwrap()
            .push(invocation.command.variables.clone());
        Some(Behaviour::exit(0))
    });
    let question = question();
    world
        .run(async |sys| Pulumi.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 3);
    for variables in seen.iter() {
        let names: Vec<&str> = variables.keys().map(String::as_str).collect();
        assert_eq!(
            names,
            [
                "DNS_TOKEN",
                "PATH",
                "PULUMI_BACKEND_URL",
                "PULUMI_CONFIG_PASSPHRASE",
                "PULUMI_SKIP_UPDATE_CHECK"
            ]
        );
        assert_eq!(variables["PULUMI_SKIP_UPDATE_CHECK"], "true");
    }
}

#[test]
fn pulumi_names_its_secrets_so_the_forge_gives_them_to_the_deploy() {
    assert_eq!(
        Pulumi.secrets(),
        [
            "PULUMI_BACKEND_URL",
            "PULUMI_CONFIG_PASSPHRASE",
            "PULUMI_ACCESS_TOKEN"
        ]
    );
}

#[test]
fn a_run_that_fails_shows_what_pulumi_said() {
    let (mut world, _) = world(1, "[]", 1);
    let question = question();
    let error = world
        .run(async |sys| Pulumi.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "pulumi up in qa exited with status 1:\nerror: update failed\n  fix: correct what pulumi reports, then deploy again"
    );
}

/// Over many seeds, with the checkout at any commit: `pulumi` runs in the
/// project of `{context}` of the build, and never in the checkout.
#[test]
fn pulumi_runs_in_the_context_of_the_build_and_never_in_the_checkout() {
    sim::check(|seeded| {
        let (mut world, calls) = world(seeded.seed(), "[{\"name\": \"qa\"}]", 0);
        let question = question();
        world
            .run(async |sys| Pulumi.run(sys, &question).await)
            .finished()
            .unwrap()
            .unwrap();
        world
            .run(async |sys| Pulumi.preview(sys, &question).await)
            .finished()
            .unwrap()
            .unwrap();
        let calls = calls.lock().unwrap();
        assert!(!calls.is_empty());
        for (program, _, folder) in calls.iter() {
            assert_eq!(program, "pulumi");
            assert_eq!(folder, Path::new("/cache/builds/infra/infra"));
        }
    });
}

#[test]
fn a_preview_shows_what_pulumi_preview_prints_and_changes_nothing() {
    let (mut world, calls) = world(1, "[{\"name\": \"dev\"}, {\"name\": \"qa\"}]", 0);
    let question = question();
    let preview = world
        .run(async |sys| Pulumi.preview(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(preview, PREVIEW.trim_end());
    assert_eq!(
        *calls.lock().unwrap(),
        [
            pulumi_call(&["install"]),
            pulumi_call(&["stack", "ls", "--json"]),
            pulumi_call(&["preview", "-s", "qa", "--refresh"]),
        ]
    );
}

#[test]
fn a_preview_of_an_environment_with_no_state_says_that_pulumi_up_makes_it() {
    let (mut world, calls) = world(1, "[{\"name\": \"dev\"}]", 0);
    let question = question();
    let preview = world
        .run(async |sys| Pulumi.preview(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        preview,
        "Pulumi has no state for qa yet. pulumi up makes it, with each resource of the program."
    );
    assert!(
        !calls
            .lock()
            .unwrap()
            .iter()
            .any(|(_, arguments, _)| arguments[0] == "preview" || arguments[0] == "up"),
        "a preview runs neither pulumi preview nor pulumi up here"
    );
}

#[test]
fn a_state_can_carry_its_organization_and_project() {
    assert!(has_state(r#"[{"name": "acme/infra/qa"}]"#, "qa").unwrap());
    assert!(!has_state(r#"[{"name": "acme/infra/qa2"}]"#, "qa").unwrap());
    assert!(!has_state("[]", "qa").unwrap());
}

#[test]
fn a_list_that_urepo_cannot_read_names_the_fix() {
    let error = has_state("Pulumi has no states", "qa").unwrap_err();
    assert!(
        error.to_string().contains("\n  fix: "),
        "{error} names no fix"
    );
}
