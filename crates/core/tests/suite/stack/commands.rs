//! The commands of Table 8: dry runs, failures, down, status and logs.

use std::path::Path;

use urepo_core::model::DryRun;
use urepo_core::stack::{FollowEnding, StackError, StackService, Stacks, Volumes};
use urepo_core::{Error, Fault};

use urepo_sys::sim::World;

use crate::support::stack::{self, Collected, FakeDriver};

const ROOT: &str = "/work/a";

#[test]
fn a_dry_run_shows_the_one_command_and_starts_nothing() {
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
    let id = view.worktree.identifier.clone();
    assert_eq!(view.command, ["fake", "up", &format!("urepo-cloud-{id}")]);
    assert_eq!(view.follow[1], "logs");
    assert_eq!(view.ports.len(), 4, "a dry run shows the ports");
}

#[test]
fn a_dry_run_of_down_shows_the_volumes_flag_and_stops_nothing() {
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
    assert_eq!(view.command[1], "down --volumes");
}

/// §11: stacks that compose refuses to bring up are the user's stacks
/// failing, a state of the view that exits 1, not urepo failing.
#[test]
fn a_failing_start_is_the_views_failure_with_the_output() {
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
    assert_eq!(
        failure.reason,
        format!("`{}` exited with status 1", view.command.join(" "))
    );
    assert_eq!(failure.output, "service db is unhealthy");
    assert_eq!(fake.calls().len(), 1, "one compose call");
}

#[test]
fn down_with_volumes_passes_the_confirmed_choice() {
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
    assert_eq!(fake.calls(), ["down --volumes hub/db hub/api"]);
    assert_eq!(view.volumes, Volumes::DeleteConfirmed);
}

#[test]
fn status_lists_the_services_of_the_worktrees_compose_project() {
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
    assert_eq!(view.services, [service]);
    let specs = fake.specs.lock().unwrap();
    let covered: Vec<&str> = specs[0].projects.iter().map(|name| name.as_str()).collect();
    assert_eq!(
        covered,
        ["hub/api", "hub/db", "other", "portal", "portal/web"]
    );
}

#[test]
fn logs_pass_the_output_of_a_stack_and_what_it_requires() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let observer = Collected::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.logs("hub/api", &observer, DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(view.project.as_str(), "hub/api");
    assert_eq!(view.command[1], "logs");
    assert_eq!(view.ending, Some(FollowEnding::Stopped));
    let specs = fake.specs.lock().unwrap();
    let covered: Vec<&str> = specs[0].projects.iter().map(|name| name.as_str()).collect();
    assert_eq!(covered, ["hub/db", "hub/api"]);
    let lines = observer.lines.lock().unwrap();
    assert_eq!(lines.len(), 2);
    assert!(lines[1].ends_with(": ready\n"), "{lines:?}");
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
            reason: format!("`{}` exited with status 1", view.command.join(" ")),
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
    let variables = urepo_core::stack::port_variables(&graph).unwrap();
    let first = stack::first_port(ROOT);
    let shown: Vec<(String, String)> = variables
        .iter()
        .filter(|(name, _)| name.as_str().starts_with("UREPO_PORT_"))
        .map(|(name, port)| (name.to_string(), port.clone()))
        .collect();
    assert_eq!(
        shown,
        [
            ("UREPO_PORT_HUB_API_API".to_owned(), first.to_string()),
            ("UREPO_PORT_HUB_DB_DB".to_owned(), (first + 1).to_string()),
            ("UREPO_PORT_OTHER_OTHER".to_owned(), (first + 2).to_string()),
            ("UREPO_PORT_PORTAL_WEB".to_owned(), (first + 3).to_string()),
        ]
    );
    // Each stack's compose project comes too: the worktree's one.
    let api = &variables[&"UREPO_STACK_HUB_API".parse().unwrap()];
    let db = &variables[&"UREPO_STACK_HUB_DB".parse().unwrap()];
    assert_eq!(api, db);
    assert!(api.starts_with("urepo-cloud-"), "{api}");
}

#[test]
fn a_workspace_that_names_no_port_exports_no_port() {
    let mut world = World::new(1);
    world.set_home_folder(stack::HOME);
    stack::write_workspace(&mut world, ROOT, "[\"compose\"]", &[("api", "[stack]\n")]);
    let graph = stack::load(&mut world, ROOT);
    let variables = urepo_core::stack::port_variables(&graph).unwrap();
    let names: Vec<String> = variables.keys().map(ToString::to_string).collect();
    assert_eq!(names, ["UREPO_STACK_API"]);
}

#[test]
fn more_than_sixty_four_port_names_are_an_error() {
    let mut world = World::new(1);
    world.set_home_folder(stack::HOME);
    let names: Vec<String> = (0..65).map(|index| format!("\"p{index}\"")).collect();
    let file = format!("[stack]\nports = [{}]\n", names.join(", "));
    stack::write_workspace(&mut world, ROOT, "[\"compose\"]", &[("api", &file)]);
    let graph = stack::load(&mut world, ROOT);
    let error = urepo_core::stack::port_variables(&graph).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the stacks name 65 ports, and a worktree has a block of 64"
    );
    assert_eq!(error.exit_status().code(), 2);
}
