use std::sync::{Arc, Mutex};

use urepo_api::{Port, ServiceState};
use urepo_sys::sim::{Behaviour, World};

use super::*;

fn question() -> ServicesQuestion {
    ServicesQuestion {
        root: "/work/acme".into(),
        worktree: "urepo-acme-1a2b3c4d".to_owned(),
        files: vec!["a/compose.yaml".to_owned()],
        ports: vec![Port {
            project: "a".to_owned(),
            name: "db".to_owned(),
            port: 20_418,
        }],
    }
}

/// A world whose `docker` answers each command by its first word after
/// the files, and keeps each command it was asked.
fn world(
    answers: &'static [(&'static str, i32, &'static str)],
) -> (World, Arc<Mutex<Vec<Command>>>) {
    let mut world = World::new(1);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    world.process(move |invocation| {
        kept.lock().ok()?.push(invocation.command.clone());
        let word = invocation
            .command
            .arguments
            .iter()
            .skip_while(|word| *word != "--file")
            .nth(2)?;
        let (_, status, printed) = answers.iter().find(|(first, _, _)| first == word)?;
        Some(Behaviour::exit(*status).stdout(*printed))
    });
    (world, asked)
}

#[test]
fn a_command_names_the_project_of_the_worktree_each_file_and_each_port() {
    let (mut world, asked) = world(&[("up", 0, "")]);
    let answered = world
        .run(async |sys| Compose.up(sys, &question()).await)
        .finished();
    assert_eq!(answered.map(|result| result.is_ok()), Some(true));
    let asked = asked.lock().map(|asked| asked.clone()).unwrap_or_default();
    assert_eq!(asked[0].program, "docker");
    assert_eq!(
        asked[0].arguments,
        [
            "compose",
            "--project-name",
            "urepo-acme-1a2b3c4d",
            "--file",
            "/work/acme/a/compose.yaml",
            "up",
            "--wait"
        ]
    );
    assert_eq!(
        asked[0]
            .variables
            .get("UREPO_PORT_A_DB")
            .map(String::as_str),
        Some("20418")
    );
}

#[test]
fn status_lists_each_service_of_the_files_with_its_state_and_port() {
    let (mut world, _) = world(&[
        ("config", 0, "db\nworker\nweb\n"),
        (
            "ps",
            0,
            "{\"Service\":\"db\",\"State\":\"running\",\"Health\":\"healthy\",\"Publishers\":[{\"URL\":\"0.0.0.0\",\"PublishedPort\":20418}]}\n{\"Service\":\"web\",\"State\":\"running\",\"Health\":\"starting\"}\n",
        ),
    ]);
    let statuses = world
        .run(async |sys| Compose.status(sys, &question()).await)
        .finished()
        .and_then(Result::ok)
        .unwrap_or_default();
    let shown: Vec<(&str, Option<u16>, ServiceState)> = statuses
        .iter()
        .map(|status| (status.service.as_str(), status.port, status.state))
        .collect();
    assert_eq!(
        shown,
        [
            ("db", Some(20_418), ServiceState::Ready),
            ("worker", None, ServiceState::Stopped),
            ("web", None, ServiceState::Starting),
        ]
    );
}

#[test]
fn up_passes_when_a_service_that_runs_one_time_ended_with_status_0() {
    let (mut world, _) = world(&[
        ("up", 1, "migrate exited with code 0"),
        (
            "ps",
            0,
            "{\"Service\":\"db\",\"State\":\"running\"}\n{\"Service\":\"migrate\",\"State\":\"exited\",\"ExitCode\":0}\n",
        ),
    ]);
    let answered = world
        .run(async |sys| Compose.up(sys, &question()).await)
        .finished();
    assert_eq!(answered.map(|result| result.is_ok()), Some(true));
}

#[test]
fn up_that_fails_names_what_compose_printed_and_the_fix() {
    let (mut world, _) = world(&[
        ("up", 1, "service db: port is already allocated"),
        (
            "ps",
            0,
            "{\"Service\":\"db\",\"State\":\"exited\",\"ExitCode\":1}\n",
        ),
    ]);
    let message = world
        .run(async |sys| Compose.up(sys, &question()).await)
        .finished()
        .and_then(Result::err)
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(message.contains("port is already allocated"), "{message}");
    assert!(message.contains("\n  fix: "), "{message}");
}

#[test]
fn a_missing_docker_names_the_fix() {
    let mut world = World::new(1);
    let message = world
        .run(async |sys| Compose.down(sys, &question()).await)
        .finished()
        .and_then(Result::err)
        .map(|error| error.to_string())
        .unwrap_or_default();
    assert!(message.contains("fix: install Docker"), "{message}");
}

#[test]
fn the_listing_of_an_older_compose_is_one_array() {
    let listed = listing::containers("[{\"Service\":\"db\",\"State\":\"exited\",\"ExitCode\":2}]");
    let states: Vec<ServiceState> = listed
        .unwrap_or_default()
        .iter()
        .map(Container::state)
        .collect();
    assert_eq!(states, [ServiceState::Failed]);
}

/// Two files that both name `db` would be one service of Compose: `up`
/// refuses them before it starts anything, and names both files.
#[test]
fn two_files_that_name_one_service_are_refused() {
    let mut world = World::new(1);
    let asked = Arc::new(Mutex::new(Vec::new()));
    let kept = Arc::clone(&asked);
    world.process(move |invocation| {
        let arguments = &invocation.command.arguments;
        kept.lock().ok()?.push(arguments.join(" "));
        let printed = if arguments
            .iter()
            .any(|word| word.ends_with("a/compose.yaml"))
        {
            "a\ndb\n"
        } else {
            "db\n"
        };
        Some(Behaviour::exit(0).stdout(printed))
    });
    let mut both = question();
    both.files.push("b/compose.yaml".to_owned());
    let answered = world
        .run(async |sys| {
            Compose
                .up(sys, &both)
                .await
                .map_err(|error| error.to_string())
        })
        .finished()
        .unwrap_or(Ok(()));
    assert_eq!(
        answered,
        Err("a/compose.yaml and b/compose.yaml both have a service db, and Compose would run them as one\n  fix: rename db in one of them".to_owned())
    );
    let asked = asked.lock().map(|asked| asked.clone()).unwrap_or_default();
    assert!(asked.iter().all(|call| !call.contains(" up")), "{asked:?}");
}
