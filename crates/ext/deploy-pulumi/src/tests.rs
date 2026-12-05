//! The questions `build`, `run`, and `preview`, in a simulated world.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use urepo_api::{Build, ProjectPlace, TaskName, TaskOutcome, TasksError};
use urepo_sys::sim::{self, Behaviour, World};

use super::*;

/// The commit of the build, as git prints it.
const COMMIT: &str = "3e1f0c2a9d4b7e1f0c2a9d4b7e1f0c2a9d4b7e1f";

/// Another commit of `main`.
const OTHER: &str = "7b9d4a5c1e8f2a3b4c5d6e7f8a9b0c1d2e3f4a5b";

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

/// A world whose checkout is at `head`, whose Pulumi program has the states
/// `states`, and whose `pulumi up` exits with `up`, with each call kept.
fn world(seed: u64, head: &'static str, states: &'static str, up: i32) -> (World, Calls) {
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
            ("git", ["rev-parse", "HEAD"]) => Behaviour::exit(0).stdout(format!("{head}\n")),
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
        context: PathBuf::from("/work/acme"),
        project: ProjectPlace {
            name: "infra".to_owned(),
            path: "infra".to_owned(),
            settings: BTreeMap::new(),
            outputs: BTreeMap::new(),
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
        files: PathBuf::from("/work/acme"),
    }
}

/// `pulumi` with `arguments` and `--non-interactive`, in the folder of the
/// project.
fn pulumi_call(arguments: &[&str]) -> Call {
    (
        "pulumi".to_owned(),
        arguments
            .iter()
            .chain(&["--non-interactive"])
            .map(|word| (*word).to_owned())
            .collect(),
        PathBuf::from("/work/acme/infra"),
    )
}

fn git_call() -> Call {
    (
        "git".to_owned(),
        vec!["rev-parse".to_owned(), "HEAD".to_owned()],
        PathBuf::from("/work/acme"),
    )
}

#[test]
fn a_build_makes_nothing() {
    let mut world = World::new(1);
    let question = BuildQuestion {
        root: PathBuf::from("/work/acme"),
        context: PathBuf::from("/work/acme"),
        project: question().project,
        commit: COMMIT.parse().unwrap(),
        environment: None,
        registry: Some("ghcr.io/acme/acme/infra".to_owned()),
        registry_login: None,
    };
    let answer = world
        .run(async |sys| Pulumi.build(sys, &question, &NoTasks).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(answer, BuildAnswer::default());
}

#[test]
fn a_run_selects_the_state_of_the_environment_and_runs_pulumi_up_with_refresh() {
    let (mut world, calls) = world(1, COMMIT, "[]", 0);
    let question = question();
    world
        .run(async |sys| Pulumi.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        *calls.lock().unwrap(),
        [
            git_call(),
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
fn pulumi_gets_the_secrets_of_the_environment() {
    let mut world = World::new(1);
    world.set_variable("PULUMI_BACKEND_URL", "s3://acme-pulumi");
    world.set_variable("PULUMI_CONFIG_PASSPHRASE", "acme-passphrase");
    let seen: Arc<Mutex<Vec<[Option<String>; 3]>>> = Arc::default();
    let kept = Arc::clone(&seen);
    world.process(move |invocation| {
        if invocation.command.program == "git" {
            return Some(Behaviour::exit(0).stdout(COMMIT));
        }
        kept.lock().unwrap().push(
            [
                "PULUMI_BACKEND_URL",
                "PULUMI_CONFIG_PASSPHRASE",
                "PULUMI_SKIP_UPDATE_CHECK",
            ]
            .map(|name| invocation.variable(name).map(str::to_owned)),
        );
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
        assert_eq!(
            *variables,
            ["s3://acme-pulumi", "acme-passphrase", "true"].map(|value| Some(value.to_owned()))
        );
    }
}

#[test]
fn a_run_that_fails_shows_what_pulumi_said() {
    let (mut world, _) = world(1, COMMIT, "[]", 1);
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

#[test]
fn a_run_refuses_a_checkout_at_another_commit() {
    let (mut world, calls) = world(1, OTHER, "[]", 0);
    let question = question();
    let error = world
        .run(async |sys| Pulumi.run(sys, &question).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "infra@qa runs the Pulumi program of 3e1f0c2, and the checkout is at 7b9d4a5\n  fix: run the deploy in a checkout of 3e1f0c2"
    );
    assert_eq!(*calls.lock().unwrap(), [git_call()]);
}

/// Over many seeds, with the checkout at the commit or not: `pulumi` runs
/// only on a checkout at the commit of the build.
#[test]
fn pulumi_runs_only_on_a_checkout_at_the_commit_of_the_build() {
    sim::check(|seeded| {
        let head = if seeded.seed() % 2 == 0 {
            COMMIT
        } else {
            OTHER
        };
        let (mut world, calls) = world(seeded.seed(), head, "[{\"name\": \"qa\"}]", 0);
        let question = question();
        let ran = world
            .run(async |sys| Pulumi.run(sys, &question).await)
            .finished()
            .unwrap();
        let previewed = world
            .run(async |sys| Pulumi.preview(sys, &question).await)
            .finished()
            .unwrap();
        let pulumi_ran = calls
            .lock()
            .unwrap()
            .iter()
            .any(|(program, _, _)| program == "pulumi");
        assert_eq!(ran.is_ok(), head == COMMIT);
        assert_eq!(previewed.is_ok(), head == COMMIT);
        assert_eq!(pulumi_ran, head == COMMIT);
    });
}

#[test]
fn a_preview_shows_what_pulumi_preview_prints_and_changes_nothing() {
    let (mut world, calls) = world(1, COMMIT, "[{\"name\": \"dev\"}, {\"name\": \"qa\"}]", 0);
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
            git_call(),
            pulumi_call(&["install"]),
            pulumi_call(&["stack", "ls", "--json"]),
            pulumi_call(&["preview", "-s", "qa", "--refresh"]),
        ]
    );
}

#[test]
fn a_preview_of_an_environment_with_no_state_says_that_pulumi_up_makes_it() {
    let (mut world, calls) = world(1, COMMIT, "[{\"name\": \"dev\"}]", 0);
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
