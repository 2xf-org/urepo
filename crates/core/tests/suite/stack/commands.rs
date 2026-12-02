//! The commands of Table 8: dry runs, failures, down, status and logs.

use std::path::Path;

use urepo_core::model::DryRun;
use urepo_core::stack::{FollowEnding, StackError, StackService, Stacks, Volumes};
use urepo_core::{Error, Fault};

use urepo_sys::sim::World;

use crate::support::stack::{self, Collected, FakeDriver};

const ROOT: &str = "/work/a";

#[test]
fn a_dry_run_lists_the_commands_in_order_and_starts_nothing() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.up(Some("portal"), Path::new(ROOT), DryRun::On).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(view.dry_run, DryRun::On);
    assert!(fake.calls().is_empty(), "the driver was called");
    let listed: Vec<Vec<String>> = view
        .stacks
        .iter()
        .flat_map(|stack| stack.commands.iter().cloned())
        .collect();
    let id = view.worktree.identifier.clone();
    assert_eq!(listed.len(), 4, "one command per stack: {listed:?}");
    assert_eq!(
        listed[0],
        ["fake", "up", &format!("urepo-cloud-{id}-portal")]
    );
    assert_eq!(
        listed[1],
        ["fake", "up", &format!("urepo-cloud-{id}-hub_2fdb")]
    );
    assert_eq!(
        view.network.find[1], "find network",
        "the network is looked for once"
    );
    assert_eq!(view.network.create[1], "network");
    assert_eq!(view.follow.len(), 2);
    assert!(view.ports.is_empty() && view.block.is_none());
    let touched = world
        .files()
        .paths()
        .any(|path| path.starts_with("/home/user/.urepo") || path.ends_with("ports.toml"));
    assert!(!touched, "a dry run leased or recorded ports");
}

#[test]
fn a_dry_run_of_down_lists_the_volumes_flag_and_stops_nothing() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks
                .down(Some("other"), Volumes::DeleteConfirmed, DryRun::On)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert!(fake.calls().is_empty());
    assert_eq!(view.stacks[0].commands[0][1], "down --volumes");
}

/// §11: a stack that compose refuses to bring up is the user's stack
/// failing, a state of the view that exits 1, not urepo failing.
#[test]
fn a_failing_start_stops_the_sequence_and_reports_the_project_and_the_output() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::failing("hub/api");
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks
                .up(Some("portal"), Path::new(ROOT), DryRun::Off)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    let failure = view.failure.as_ref().expect("the start failed");
    assert_eq!(failure.project.as_str(), "hub/api");
    assert_eq!(failure.step, "start");
    let api = view
        .stacks
        .iter()
        .find(|stack| stack.project == failure.project)
        .expect("the failed stack is listed");
    assert_eq!(
        failure.reason,
        format!("`fake up {}` exited with status 1", api.compose_project)
    );
    assert_eq!(failure.output, "service db is unhealthy");
    let started: Vec<&str> = view
        .started
        .iter()
        .map(|project| project.as_str())
        .collect();
    assert_eq!(started, ["portal", "hub/db"]);
    assert!(view.followed().is_empty(), "a failed start follows nothing");
    assert!(
        !fake.calls().iter().any(|call| call == "up portal/web"),
        "the sequence went on after the failure"
    );
}

#[test]
fn down_with_volumes_passes_the_confirmed_choice_to_every_stack() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks
                .down(Some("hub"), Volumes::DeleteConfirmed, DryRun::Off)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        fake.calls(),
        ["down --volumes hub/api", "down --volumes hub/db"]
    );
    assert_eq!(view.volumes, Volumes::DeleteConfirmed);
}

#[test]
fn status_lists_every_stack_of_the_worktree_with_its_services() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let service = StackService {
        name: "db".to_owned(),
        state: "running".to_owned(),
        health: Some("healthy".to_owned()),
        addresses: vec!["localhost:20001".to_owned()],
    };
    let fake = FakeDriver {
        services: vec![service.clone()],
        ..FakeDriver::default()
    };
    let view = world
        .run(async |sys| Stacks::new(sys, &graph, &fake)?.status().await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(view.v, 1);
    let projects: Vec<&str> = view
        .stacks
        .iter()
        .map(|stack| stack.project.as_str())
        .collect();
    assert_eq!(
        projects,
        ["hub/api", "hub/db", "other", "portal", "portal/web"]
    );
    let db = view
        .stacks
        .iter()
        .find(|stack| stack.project.as_str() == "hub/db")
        .unwrap();
    assert_eq!(db.services, [service]);
    assert!(view.stacks[0].services.is_empty());
}

#[test]
fn logs_pass_the_output_of_one_stack_with_its_project() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let observer = Collected::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.logs("hub/db", &observer, DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(view.project.as_str(), "hub/db");
    assert_eq!(view.command[1], "logs");
    assert_eq!(view.ending, Some(FollowEnding::Stopped));
    let lines = observer.lines.lock().unwrap();
    assert_eq!(
        *lines,
        [
            ("hub/db".to_owned(), "hub/db: starting\n".to_owned()),
            ("hub/db".to_owned(), "hub/db: ready\n".to_owned()),
        ]
    );
}

#[test]
fn logs_that_compose_stops_following_say_why() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::failing("hub/db");
    let observer = Collected::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.logs("hub/db", &observer, DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        view.ending,
        Some(FollowEnding::Failed {
            reason: format!("`fake logs {}` exited with status 1", view.compose_project),
        })
    );
}

#[test]
fn logs_of_a_project_without_a_stack_are_an_error() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let observer = Collected::default();
    let error = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.logs("portal/shared", &observer, DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(matches!(error, Error::Stack(StackError::NoStack { .. })));
}

#[test]
fn tasks_get_the_ports_of_the_worktree_as_variables() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let variables = world
        .run(async |sys| urepo_core::stack::port_variables(sys, &graph))
        .finished()
        .unwrap()
        .unwrap();
    let shown: Vec<(String, String)> = variables
        .iter()
        .filter(|(name, _)| name.as_str().starts_with("UREPO_PORT_"))
        .map(|(name, port)| (name.to_string(), port.clone()))
        .collect();
    assert_eq!(
        shown,
        [
            ("UREPO_PORT_HUB_API_API".to_owned(), "20000".to_owned()),
            ("UREPO_PORT_HUB_DB_DB".to_owned(), "20001".to_owned()),
            ("UREPO_PORT_OTHER_OTHER".to_owned(), "20002".to_owned()),
            ("UREPO_PORT_PORTAL_WEB".to_owned(), "20003".to_owned()),
        ]
    );
    // Each stack's compose project comes too, the name `urepo stack up` gives it.
    let api = &variables[&"UREPO_STACK_HUB_API".parse().unwrap()];
    assert!(
        api.starts_with("urepo-") && api.ends_with("-hub_2fapi"),
        "{api}"
    );
}

#[test]
fn a_workspace_that_names_no_port_exports_no_port_and_leases_nothing() {
    let mut world = World::new(1);
    world.set_home_folder(stack::HOME);
    stack::write_workspace(&mut world, ROOT, "[\"compose\"]", &[("api", "[stack]\n")]);
    let graph = stack::load(&mut world, ROOT);
    let variables = world
        .run(async |sys| urepo_core::stack::port_variables(sys, &graph))
        .finished()
        .unwrap()
        .unwrap();
    let names: Vec<String> = variables.keys().map(ToString::to_string).collect();
    assert_eq!(names, ["UREPO_STACK_API"]);
    assert!(stack::leases(world.files()).is_empty());
}

#[test]
fn more_than_sixty_four_port_names_are_an_error() {
    let mut world = World::new(1);
    world.set_home_folder(stack::HOME);
    let names: Vec<String> = (0..65).map(|index| format!("\"p{index}\"")).collect();
    let file = format!("[stack]\nports = [{}]\n", names.join(", "));
    stack::write_workspace(&mut world, ROOT, "[\"compose\"]", &[("api", &file)]);
    let graph = stack::load(&mut world, ROOT);
    let error = world
        .run(async |sys| urepo_core::stack::port_variables(sys, &graph))
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "the stacks name 65 ports, and a worktree has a block of 64"
    );
    assert_eq!(error.exit_status().code(), 2);
}
