//! The block of a worktree, which its worktree hash picks, and the probe for
//! a port another program holds.

use std::path::Path;

use urepo_core::model::DryRun;
use urepo_core::stack::{StackError, StackService, Stacks};
use urepo_core::{Error, Fault};

use crate::support::stack::{self, FakeDriver};

const A: &str = "/work/a";

#[test]
fn ports_come_from_the_worktree_hash_and_write_no_file() {
    let mut world = stack::world(1, &[A]);
    let graph = stack::load(&mut world, A);
    let before: Vec<_> = world.files().paths().map(Path::to_path_buf).collect();
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake).unwrap();
            stacks.up(Some("portal"), Path::new(A), DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    let block = view.block.expect("the stacks name ports");
    assert_eq!(block.first, stack::first_port(A));
    assert_eq!(block.last, block.first + 63);
    let after: Vec<_> = world.files().paths().map(Path::to_path_buf).collect();
    assert_eq!(before, after, "no lease and no record is written");

    let dry = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake).unwrap();
            stacks.up(Some("portal"), Path::new(A), DryRun::On).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(dry.ports, view.ports, "a dry run shows the same ports");
}

#[test]
fn a_port_another_program_holds_stops_up_and_names_the_port() {
    let mut world = stack::world(2, &[A]);
    let graph = stack::load(&mut world, A);
    let db = stack::first_port(A) + 1;
    world.hold_port(db);
    let fake = FakeDriver::default();
    let error = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake).unwrap();
            stacks.up(Some("portal"), Path::new(A), DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        matches!(&error, Error::Stack(StackError::PortInUse { port, .. }) if *port == db),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        format!(
            "port {db} of `hub/db:db` (UREPO_PORT_HUB_DB_DB) is in use by another program on this \
             machine; stop that program and start the stack again"
        )
    );
    assert_eq!(error.exit_status().code(), 4);
    assert!(fake.calls().iter().all(|call| !call.starts_with("up ")));
}

#[test]
fn a_port_the_worktrees_running_stack_publishes_is_not_a_clash() {
    let mut world = stack::world(3, &[A]);
    let graph = stack::load(&mut world, A);
    let db = stack::first_port(A) + 1;
    world.hold_port(db);
    let fake = FakeDriver {
        services: vec![StackService {
            name: "db".to_owned(),
            state: "running".to_owned(),
            health: None,
            addresses: vec![format!("localhost:{db}")],
        }],
        ..FakeDriver::default()
    };
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake).unwrap();
            stacks.up(Some("portal"), Path::new(A), DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert!(view.failure.is_none());
}

#[test]
fn a_port_of_a_stack_that_is_not_starting_is_not_probed() {
    let mut world = stack::world(4, &[A]);
    let graph = stack::load(&mut world, A);
    world.hold_port(stack::first_port(A) + 2);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake).unwrap();
            stacks.up(Some("portal"), Path::new(A), DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert!(
        view.failure.is_none(),
        "`other` holds the port and does not start"
    );
}
