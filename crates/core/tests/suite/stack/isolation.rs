//! Two worktrees of one workspace on one machine (the acceptance test of
//! W8), and the stability of ports across runs.

use std::collections::BTreeSet;
use std::path::Path;

use futures::future;
use urepo_core::model::DryRun;
use urepo_core::stack::{StackUpView, Stacks};

use urepo_sys::sim::World;

use crate::support::stack::{self, FakeDriver};

const A: &str = "/work/a";
const B: &str = "/work/b";

fn identifier(path: &str) -> String {
    blake3::hash(path.as_bytes()).to_hex()[..8].to_owned()
}

async fn up(stacks: &Stacks<'_>, root: &str) -> StackUpView {
    stacks
        .up(Some("portal"), Path::new(root), DryRun::Off)
        .await
        .expect("the stacks start")
}

#[test]
fn two_worktrees_share_no_name_no_network_and_no_port() {
    let mut world = stack::world(3, &[A, B]);
    let graph_a = stack::load(&mut world, A);
    let graph_b = stack::load(&mut world, B);
    let fake = FakeDriver::default();
    let (view_a, view_b) = world
        .run(async |sys| {
            let stacks_a = Stacks::new(sys, &graph_a, &fake).unwrap();
            let stacks_b = Stacks::new(sys, &graph_b, &fake).unwrap();
            future::join(up(&stacks_a, A), up(&stacks_b, B)).await
        })
        .finished()
        .unwrap();

    assert_eq!(view_a.worktree.identifier, identifier(A));
    assert_eq!(view_b.worktree.identifier, identifier(B));
    assert_ne!(view_a.worktree.identifier, view_b.worktree.identifier);
    assert_ne!(view_a.worktree.network, view_b.worktree.network);
    assert_eq!(
        view_a.worktree.network,
        format!("urepo-cloud-{}", identifier(A))
    );

    let names = |view: &StackUpView| -> BTreeSet<String> {
        view.stacks
            .iter()
            .map(|stack| stack.compose_project.clone())
            .collect()
    };
    assert!(names(&view_a).is_disjoint(&names(&view_b)));
    assert!(names(&view_a).contains(&format!("urepo-cloud-{}-hub_2fapi", identifier(A))));

    let block_a = view_a.block.expect("worktree a leased a block");
    let block_b = view_b.block.expect("worktree b leased a block");
    assert!(block_a.last < block_b.first || block_b.last < block_a.first);
    let ports = |view: &StackUpView| -> BTreeSet<u16> {
        view.ports
            .iter()
            .map(|assignment| assignment.port)
            .collect()
    };
    assert!(ports(&view_a).is_disjoint(&ports(&view_b)));
    for port in ports(&view_a) {
        assert!((block_a.first..=block_a.last).contains(&port));
    }

    stack::assert_leases_are_sound(world.files());
    assert_eq!(stack::leases(world.files()).len(), 2);
}

#[test]
fn compose_sees_each_worktrees_ports_as_variables() {
    let mut world = stack::world(3, &[A, B]);
    let graph_a = stack::load(&mut world, A);
    let graph_b = stack::load(&mut world, B);
    let fake = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks_a = Stacks::new(sys, &graph_a, &fake).unwrap();
            let stacks_b = Stacks::new(sys, &graph_b, &fake).unwrap();
            future::join(up(&stacks_a, A), up(&stacks_b, B)).await
        })
        .finished()
        .unwrap();
    let specs = fake.specs.lock().unwrap();
    let port_of = |worktree: &str| -> String {
        let spec = specs
            .iter()
            .find(|spec| spec.folder.starts_with(worktree) && spec.project.as_str() == "hub/api")
            .unwrap();
        spec.variables["UREPO_PORT_HUB_API_API"].clone()
    };
    assert_ne!(port_of(A), port_of(B));
    let spec = specs
        .iter()
        .find(|spec| spec.project.as_str() == "portal")
        .unwrap();
    let names: Vec<&str> = spec.variables.keys().map(String::as_str).collect();
    assert_eq!(
        names,
        [
            "UREPO_PORT_HUB_API_API",
            "UREPO_PORT_HUB_DB_DB",
            "UREPO_PORT_OTHER_OTHER",
            "UREPO_PORT_PORTAL_WEB"
        ],
        "every stack gets the ports of the whole worktree"
    );
}

#[test]
fn a_name_keeps_its_port_across_runs_and_a_new_name_takes_the_next_free_one() {
    let mut world = stack::world(5, &[A]);
    let graph = stack::load(&mut world, A);
    let fake = FakeDriver::default();
    let run = |world: &mut World, graph: &urepo_core::graph::Graph| {
        world
            .run(async |sys| {
                let stacks = Stacks::new(sys, graph, &fake).unwrap();
                up(&stacks, A).await
            })
            .finished()
            .unwrap()
    };
    let ports = |view: &StackUpView| -> Vec<(String, u16)> {
        view.ports
            .iter()
            .map(|assignment| (assignment.variable.clone(), assignment.port))
            .collect()
    };
    let first = run(&mut world, &graph);
    let second = run(&mut world, &graph);
    assert_eq!(ports(&first), ports(&second));
    assert_eq!(
        ports(&first),
        [
            ("UREPO_PORT_HUB_API_API".to_owned(), 20_000),
            ("UREPO_PORT_HUB_DB_DB".to_owned(), 20_001),
            ("UREPO_PORT_OTHER_OTHER".to_owned(), 20_002),
            ("UREPO_PORT_PORTAL_WEB".to_owned(), 20_003),
        ]
    );

    let mut projects = stack::PROJECTS;
    projects[3] = (
        "hub/api",
        "[project]\nrequires = [\"hub/db\"]\n[stack]\nports = [\"api\", \"metrics\"]\n",
    );
    stack::write_workspace(&mut world, A, "[\"compose\"]", &projects);
    let changed = stack::load(&mut world, A);
    let third = run(&mut world, &changed);
    let after = ports(&third);
    assert_eq!(&after[..1], &ports(&first)[..1]);
    let metrics = after
        .iter()
        .find(|(variable, _)| variable == "UREPO_PORT_HUB_API_METRICS")
        .unwrap();
    assert_eq!(metrics.1, 20_004);
    for (variable, port) in ports(&first) {
        assert!(after.contains(&(variable, port)), "a name moved");
    }
    let recorded = world
        .files()
        .read("/work/a/.urepo/local/ports.toml")
        .unwrap();
    let recorded = String::from_utf8(recorded.to_vec()).unwrap();
    assert!(recorded.contains("block = 20000"), "{recorded}");
    assert!(
        recorded.contains("\"hub/api:metrics\" = 20004"),
        "{recorded}"
    );
}
