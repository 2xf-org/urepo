//! The `compose` extension drives `docker compose` through scripted
//! processes. Docker is never started: each process is a handler of the
//! simulated world, and the output it prints was recorded from a real Docker
//! or written by hand, as each fixture says.

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use urepo_core::extension::Extension;
use urepo_core::stack::{DriverError, StackAction, StackDriver, StackSpec, Volumes};
use urepo_ext::Compose;
use urepo_sys::sim::{Behaviour, World};
use urepo_sys::{Chunk, Command, Input, Stream};

/// What `docker compose ps --format json` prints from Compose 2.21 on: one
/// JSON object per line.
///
/// Recorded from Docker 29.8.2 with Compose 5.5.0 on this repository's
/// development machine, for a stack of one `alpine` service that slept and
/// published no port, joined to an external network. The container's
/// identifier, its times and the hashes in its labels are emptied, and the
/// scratch folder in its labels is written as `/work/hub/db`.
const PS_LINES: &str = concat!(
    r#"{"Command":"\"sleep 30\"","CreatedAt":"","Engine":"","ExitCode":0,"Health":"","ID":"","Image":"alpine:latest","Labels":"com.docker.compose.config-hash=,com.docker.compose.container-number=1,com.docker.compose.oneoff=False,com.docker.compose.project.config_files=/work/hub/db/compose.yaml,-,com.docker.compose.project.working_dir=/work/hub/db,com.docker.compose.service=idle,com.docker.compose.version=5.5.0,com.docker.compose.depends_on=,com.docker.compose.image=,com.docker.compose.project=urepo-fixes2-stack","LocalVolumes":"0","Mounts":"","Name":"urepo-fixes2-stack-idle-1","Names":"urepo-fixes2-stack-idle-1","Networks":"urepo-fixes2-net","Ports":"","Project":"urepo-fixes2-stack","Publishers":[],"RunningFor":"","Service":"idle","Size":"0B","State":"running","Status":""}"#,
    "\n",
);

/// What the same command prints before Compose 2.21: one JSON array.
///
/// Hand-written from the fields Compose's documentation lists for the
/// format (`Service`, `State`, `Health`, `Publishers`), with one port
/// published twice, on IPv4 and IPv6, and one not published.
const PS_ARRAY: &str = r#"[{"Name":"x-db-1","Service":"db","State":"running","Health":"healthy","Publishers":[{"URL":"0.0.0.0","TargetPort":5432,"PublishedPort":20001,"Protocol":"tcp"},{"URL":"::","TargetPort":5432,"PublishedPort":20001,"Protocol":"tcp"},{"URL":"","TargetPort":80,"PublishedPort":0,"Protocol":"tcp"}]}]"#;

fn spec() -> StackSpec {
    StackSpec {
        project: "hub/db".parse().expect("a valid project name"),
        name: "urepo-cloud-ab12cd34-hub_2fdb".to_owned(),
        network: "urepo-cloud-ab12cd34".to_owned(),
        folder: PathBuf::from("/work/hub/db"),
        files: vec![PathBuf::from("/work/hub/db/compose.yaml")],
        profiles: vec!["data".to_owned(), "debug".to_owned()],
        build: false,
        variables: [("UREPO_PORT_HUB_DB_DB".to_owned(), "20001".to_owned())].into(),
    }
}

/// A world whose `docker` runs `script`, and the commands it was started with.
fn docker(
    script: impl Fn(&[String]) -> Option<Behaviour> + Send + 'static,
) -> (World, Arc<Mutex<Vec<Command>>>) {
    let mut world = World::new(2);
    world.set_variable("PATH", "/usr/bin");
    world.set_variable("DOCKER_HOST", "unix:///run/docker.sock");
    world.set_variable("REGISTRY_TOKEN", "read by the compose file");
    let started = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&started);
    world.process(move |invocation| {
        if invocation.command.program != "docker" {
            return None;
        }
        log.lock()
            .expect("no test panics while holding the lock")
            .push(invocation.command.clone());
        script(&invocation.command.arguments)
    });
    (world, started)
}

fn run<T>(
    world: &mut World,
    call: impl for<'a> AsyncFnOnce(&'a Compose, &'a dyn urepo_sys::Sys) -> T,
) -> T {
    let compose = Compose::new();
    world
        .run(async |sys| call(&compose, sys).await)
        .finished()
        .expect("the run is not killed")
}

fn lines(commands: &[Command]) -> Vec<String> {
    commands
        .iter()
        .map(|command| format!("{} {}", command.program, command.arguments.join(" ")))
        .collect()
}

#[test]
fn the_extension_is_named_compose_and_answers_no_question() {
    let compose = Compose::new();
    assert_eq!(compose.name().as_str(), "compose");
    assert_eq!(compose.schema(), 1);
}

#[test]
fn each_action_has_its_exact_command() {
    let compose = Compose::new();
    let spec = spec();
    let base = "docker compose --project-name urepo-cloud-ab12cd34-hub_2fdb \
                --file /work/hub/db/compose.yaml --profile data --profile debug";
    let words =
        |text: String| -> Vec<String> { text.split_whitespace().map(str::to_owned).collect() };
    assert_eq!(
        compose.command(&spec, StackAction::FindNetwork),
        words("docker network inspect urepo-cloud-ab12cd34".to_owned())
    );
    assert_eq!(
        compose.command(&spec, StackAction::Network),
        words("docker network create urepo-cloud-ab12cd34".to_owned())
    );
    assert_eq!(
        compose.command(&spec, StackAction::Up),
        words(format!("{base} --file - up --wait"))
    );
    assert_eq!(
        compose.command(&spec, StackAction::Down(Volumes::Keep)),
        words(format!("{base} down"))
    );
    assert_eq!(
        compose.command(&spec, StackAction::Down(Volumes::DeleteConfirmed)),
        words(format!("{base} down --volumes"))
    );
    assert_eq!(
        compose.command(&spec, StackAction::Follow),
        words(format!("{base} logs --follow"))
    );
}

#[test]
fn several_files_are_passed_in_order_and_build_builds_on_up() {
    let compose = Compose::new();
    let spec = StackSpec {
        files: vec![
            PathBuf::from("/work/compose.yaml"),
            PathBuf::from("/work/hub/db/compose.dev.yaml"),
            PathBuf::from("/work/compose.override.yaml"),
        ],
        build: true,
        ..spec()
    };
    let base = "docker compose --project-name urepo-cloud-ab12cd34-hub_2fdb \
                --file /work/compose.yaml --file /work/hub/db/compose.dev.yaml \
                --file /work/compose.override.yaml --profile data --profile debug";
    let words =
        |text: String| -> Vec<String> { text.split_whitespace().map(str::to_owned).collect() };
    assert_eq!(
        compose.command(&spec, StackAction::Up),
        words(format!("{base} --file - up --wait --build"))
    );
    assert_eq!(
        compose.command(&spec, StackAction::Down(Volumes::Keep)),
        words(format!("{base} down"))
    );
}

#[test]
fn up_runs_in_the_project_folder_with_the_ports_and_the_network_on_its_input() {
    let (mut world, started) = docker(|_| Some(Behaviour::exit(0)));
    run(&mut world, async |compose, sys| {
        compose.up(sys, &spec()).await
    })
    .unwrap();
    let started = started.lock().unwrap();
    assert_eq!(started.len(), 1);
    let command = &started[0];
    assert_eq!(
        lines(&started),
        [
            "docker compose --project-name urepo-cloud-ab12cd34-hub_2fdb --file /work/hub/db/compose.yaml --profile data --profile debug --file - up --wait"
        ]
    );
    assert_eq!(command.folder, PathBuf::from("/work/hub/db"));
    assert_eq!(command.variables["UREPO_PORT_HUB_DB_DB"], "20001");
    assert_eq!(command.variables["PATH"], "/usr/bin");
    assert_eq!(command.variables["DOCKER_HOST"], "unix:///run/docker.sock");
    assert_eq!(
        command.variables["REGISTRY_TOKEN"], "read by the compose file",
        "compose sees the caller's whole environment"
    );
    let Input::Bytes(input) = &command.input else {
        panic!("the network override is not on the input");
    };
    assert_eq!(
        String::from_utf8_lossy(input),
        "networks:\n  default:\n    name: urepo-cloud-ab12cd34\n    external: true\n"
    );
}

#[test]
fn a_failing_up_reports_the_command_the_status_and_what_compose_printed() {
    let (mut world, _) = docker(|_| {
        Some(
            Behaviour::exit(1)
                .stdout("container db is starting\n")
                .stderr("dependency failed to start: container db is unhealthy\n"),
        )
    });
    let error = run(&mut world, async |compose, sys| {
        compose.up(sys, &spec()).await
    })
    .unwrap_err();
    let DriverError::Exited {
        command,
        status,
        output,
    } = &error
    else {
        panic!("{error}");
    };
    assert!(command.ends_with("up --wait"));
    assert_eq!(*status, Some(1));
    assert!(output.contains("container db is starting"));
    assert!(output.contains("dependency failed to start"));
    assert!(error.to_string().contains("exited with status 1: "));
}

#[test]
fn a_network_that_exists_is_not_created_again() {
    let (mut world, started) = docker(|_| Some(Behaviour::exit(0)));
    run(&mut world, async |compose, sys| {
        compose.network(sys, &spec()).await
    })
    .unwrap();
    assert_eq!(
        lines(&started.lock().unwrap()),
        ["docker network inspect urepo-cloud-ab12cd34"]
    );
}

#[test]
fn a_network_that_is_missing_is_created() {
    let (mut world, started) =
        docker(|arguments| Some(Behaviour::exit(i32::from(arguments[1] == "inspect"))));
    run(&mut world, async |compose, sys| {
        compose.network(sys, &spec()).await
    })
    .unwrap();
    assert_eq!(
        lines(&started.lock().unwrap()),
        [
            "docker network inspect urepo-cloud-ab12cd34",
            "docker network create urepo-cloud-ab12cd34"
        ]
    );
}

#[test]
fn a_network_that_another_stack_created_first_is_not_an_error() {
    let calls = Arc::new(Mutex::new(0));
    let counted = Arc::clone(&calls);
    let (mut world, _) = docker(move |arguments| {
        let mut calls = counted.lock().unwrap();
        *calls += 1;
        let missing_at_first = arguments[1] == "inspect" && *calls == 1;
        let refused = arguments[1] == "create";
        Some(Behaviour::exit(i32::from(missing_at_first || refused)))
    });
    run(&mut world, async |compose, sys| {
        compose.network(sys, &spec()).await
    })
    .unwrap();
}

#[test]
fn down_with_volumes_passes_volumes_to_compose() {
    let (mut world, started) = docker(|_| Some(Behaviour::exit(0)));
    run(&mut world, async |compose, sys| {
        compose.down(sys, &spec(), Volumes::DeleteConfirmed).await
    })
    .unwrap();
    let lines = lines(&started.lock().unwrap());
    assert!(
        lines[0].ends_with("--profile debug down --volumes"),
        "{lines:?}"
    );
}

/// Answers `config --services` with `services`, one per line, and every other
/// command with `output`.
fn listing(
    output: &'static str,
    services: &'static str,
) -> impl Fn(&[String]) -> Option<Behaviour> {
    move |arguments| {
        if arguments.ends_with(&["config".to_owned(), "--services".to_owned()]) {
            return Some(Behaviour::exit(0).stdout(services));
        }
        Some(Behaviour::exit(0).stdout(output))
    }
}

#[test]
fn services_read_the_lines_of_compose_ps() {
    let (mut world, started) = docker(listing(PS_LINES, "idle\n"));
    let services = run(&mut world, async |compose, sys| {
        compose.services(sys, &spec()).await
    })
    .unwrap();
    assert!(lines(&started.lock().unwrap())[0].ends_with("ps --format json"));
    assert_eq!(services.len(), 1);
    assert_eq!(services[0].name, "idle");
    assert_eq!(services[0].state, "running");
    assert_eq!(services[0].health, None);
    assert!(services[0].addresses.is_empty());
}

#[test]
fn services_read_the_array_of_older_compose_and_each_published_port_once() {
    let (mut world, _) = docker(listing(PS_ARRAY, "db\n"));
    let services = run(&mut world, async |compose, sys| {
        compose.services(sys, &spec()).await
    })
    .unwrap();
    assert_eq!(services.len(), 1);
    assert_eq!(services[0].health.as_deref(), Some("healthy"));
    assert_eq!(services[0].addresses, ["localhost:20001"]);
}

#[test]
fn a_stack_that_is_not_up_has_no_services() {
    let (mut world, _) = docker(|_| Some(Behaviour::exit(0)));
    let services = run(&mut world, async |compose, sys| {
        compose.services(sys, &spec()).await
    })
    .unwrap();
    assert!(services.is_empty());
}

/// Checks that a stack with profiles lists only the services its profiles
/// turn on, since `ps` lists every container of a compose project that
/// stacks of one compose file share.
#[test]
fn services_keep_those_the_profiles_turn_on() {
    let (mut world, started) = docker(listing(PS_ARRAY, "cache\nqueue\n"));
    let services = run(&mut world, async |compose, sys| {
        compose.services(sys, &spec()).await
    })
    .unwrap();
    assert!(services.is_empty());
    let started = started.lock().unwrap();
    assert!(lines(&started)[1].ends_with("--profile data --profile debug config --services"));
}

#[test]
fn a_stack_without_profiles_lists_every_service_of_its_compose_project() {
    let (mut world, started) = docker(listing(PS_ARRAY, ""));
    let spec = StackSpec {
        profiles: Vec::new(),
        ..spec()
    };
    let services = run(&mut world, async |compose, sys| {
        compose.services(sys, &spec).await
    })
    .unwrap();
    assert_eq!(services.len(), 1);
    assert_eq!(started.lock().unwrap().len(), 1);
}

#[test]
fn output_that_is_not_json_is_unreadable() {
    let (mut world, _) = docker(|_| Some(Behaviour::exit(0).stdout("not json\n")));
    let error = run(&mut world, async |compose, sys| {
        compose.services(sys, &spec()).await
    })
    .unwrap_err();
    assert!(matches!(error, DriverError::Unreadable { .. }));
}

#[test]
fn follow_passes_each_chunk_to_the_sink_in_order() {
    let (mut world, _) = docker(|_| {
        Some(
            Behaviour::exit(0)
                .stdout("db  | ready\n")
                .stderr("db  | warn\n"),
        )
    });
    let seen = Mutex::new(Vec::new());
    run(&mut world, async |compose, sys| {
        let sink = |chunk: Chunk| seen.lock().unwrap().push((chunk.stream, chunk.bytes));
        compose.follow(sys, &spec(), &sink).await
    })
    .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert_eq!(seen[0], (Stream::Out, b"db  | ready\n".to_vec()));
    assert_eq!(seen[1], (Stream::Error, b"db  | warn\n".to_vec()));
}

#[test]
fn a_machine_without_docker_fails_in_the_world() {
    let mut world = World::new(2);
    world.set_variable("PATH", "/usr/bin");
    let error = run(&mut world, async |compose, sys| {
        compose.up(sys, &spec()).await
    })
    .unwrap_err();
    assert!(matches!(error, DriverError::World(_)), "{error}");
}

/// What `docker compose ps --all --format json` prints for a stack whose `bucket` service ran
/// once and exited with `exit_code`, beside a healthy `minio`.
fn one_shot(exit_code: i32) -> String {
    format!(
        "{{\"Service\":\"minio\",\"State\":\"running\",\"Health\":\"healthy\",\"ExitCode\":0}}\n\
         {{\"Service\":\"bucket\",\"State\":\"exited\",\"Health\":\"\",\"ExitCode\":{exit_code}}}\n"
    )
}

/// Checks that an up whose `--wait` fails only because a one-shot service exited with status 0
/// succeeds, and that the stack is listed with `--all` to see it.
#[test]
fn a_one_shot_service_that_exited_with_status_0_leaves_the_stack_up() {
    let (mut world, started) = docker(|arguments| {
        let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
        if words.ends_with(&["up", "--wait"]) {
            return Some(Behaviour::exit(1).stderr("container x-bucket-1 exited (0)\n"));
        }
        Some(Behaviour::exit(0).stdout(one_shot(0)))
    });
    run(&mut world, async |compose, sys| {
        compose.up(sys, &spec()).await
    })
    .unwrap();
    let started = started.lock().unwrap();
    assert!(lines(&started)[1].ends_with("ps --all --format json"));
}

/// Checks that an up still fails when a one-shot service exited with another status.
#[test]
fn a_one_shot_service_that_failed_fails_the_up() {
    let (mut world, _) = docker(|arguments| {
        let words: Vec<&str> = arguments.iter().map(String::as_str).collect();
        if words.ends_with(&["up", "--wait"]) {
            return Some(Behaviour::exit(1).stderr("container x-bucket-1 exited (2)\n"));
        }
        Some(Behaviour::exit(0).stdout(one_shot(2)))
    });
    let error = run(&mut world, async |compose, sys| {
        compose.up(sys, &spec()).await
    })
    .unwrap_err();
    assert!(error.to_string().contains("exited (2)"), "{error}");
}
