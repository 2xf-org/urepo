//! Port leases under concurrency and kills.

use std::path::Path;

use futures::future;
use urepo_core::model::DryRun;
use urepo_core::stack::{StackError, Stacks};
use urepo_core::{Error, Fault};
use urepo_sys::sim::{Faults, Kill, Outcome, World, check};

use crate::support::stack::{self, FakeDriver};

const A: &str = "/work/a";
const B: &str = "/work/b";

/// The scenario of the sweep: both worktrees start their stacks, and the
/// first one starts them twice at once, as two terminals would.
fn ups(
    world: &mut World,
    graphs: &[&urepo_core::graph::Graph; 2],
    fake: &FakeDriver,
) -> Outcome<Vec<Result<(), Error>>> {
    world.run(async |sys| {
        let a = Stacks::new(sys, graphs[0], fake).expect("compose is enabled");
        let b = Stacks::new(sys, graphs[1], fake).expect("compose is enabled");
        let dry_run = DryRun::Off;
        let results = future::join3(
            a.up(Some("portal"), Path::new(A), dry_run),
            b.up(Some("portal"), Path::new(B), dry_run),
            a.up(Some("portal"), Path::new(A), dry_run),
        )
        .await;
        [results.0, results.1, results.2]
            .into_iter()
            .map(|result| result.map(|_| ()))
            .collect()
    })
}

#[test]
fn a_kill_at_any_step_leaves_one_lease_per_worktree_and_never_a_shared_block() {
    let mut loader = stack::world(0, &[A, B]);
    let graph_a = stack::load(&mut loader, A);
    let graph_b = stack::load(&mut loader, B);
    let graphs = [&graph_a, &graph_b];

    let mut measured = stack::world(0, &[A, B]);
    let complete = FakeDriver::default();
    let results = ups(&mut measured, &graphs, &complete).finished().unwrap();
    assert!(results.iter().all(Result::is_ok));
    let steps = measured.trace().len() as u64;
    assert!(
        steps > 20,
        "the scenario is too short to sweep: {steps} steps"
    );

    check(|world| {
        let seed = world.seed();
        let mut killed = stack::world(seed, &[A, B]);
        killed.set_faults(Faults {
            kill: Kill::AtStep(seed % steps),
            ..Faults::NONE
        });
        let fake = FakeDriver::default();
        let first = ups(&mut killed, &graphs, &fake);
        assert!(matches!(first, Outcome::Killed));
        stack::assert_leases_are_sound(killed.files());

        killed.set_faults(Faults::NONE);
        let fake = FakeDriver::default();
        let results = ups(&mut killed, &graphs, &fake).finished().unwrap();
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        stack::assert_leases_are_sound(killed.files());
        let leases = stack::leases(killed.files());
        assert_eq!(leases.len(), 2, "each worktree has exactly one lease");
    });
}

#[test]
fn every_block_leased_is_an_error_that_names_the_stale_leases() {
    let mut world = stack::world(1, &[A]);
    let graph = stack::load(&mut world, A);
    for index in 0..199 {
        let first = 20_000 + index * 64;
        world.files_mut().write(
            format!("{}/.urepo/ports/{first}.lease", stack::HOME),
            format!("worktree = \"/gone/{index}\"\n"),
        );
    }
    let error = world
        .run(async |sys| urepo_core::stack::port_variables(sys, &graph))
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        matches!(&error, Error::Stack(StackError::NoFreeBlock { stale }) if stale.len() == 199)
    );
    assert!(error.to_string().starts_with(
        "every block of host ports is leased; these leases name worktrees that no longer exist"
    ));
    assert_eq!(error.exit_status().code(), 4);
}

#[test]
fn a_lease_names_its_worktree() {
    let mut world = stack::world(1, &[A]);
    let graph = stack::load(&mut world, A);
    world
        .run(async |sys| urepo_core::stack::port_variables(sys, &graph))
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(stack::leases(world.files()), [(20_000, A.to_owned())]);
}

#[test]
fn a_second_worktree_takes_the_next_block() {
    let mut world = stack::world(1, &[A, B]);
    let graph_a = stack::load(&mut world, A);
    let graph_b = stack::load(&mut world, B);
    for graph in [&graph_a, &graph_b, &graph_a] {
        world
            .run(async |sys| urepo_core::stack::port_variables(sys, graph))
            .finished()
            .unwrap()
            .unwrap();
    }
    assert_eq!(
        stack::leases(world.files()),
        [(20_000, A.to_owned()), (20_064, B.to_owned())]
    );
}
