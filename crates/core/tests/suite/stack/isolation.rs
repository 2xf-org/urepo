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

    let block_a = view_a.block.expect("worktree a has a block");
    let block_b = view_b.block.expect("worktree b has a block");
    assert_eq!(block_a.first, stack::first_port(A));
    assert_eq!(block_b.first, stack::first_port(B));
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
fn ports_follow_the_declarations_and_stay_the_same_across_runs() {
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
    let first = stack::first_port(A);
    let once = run(&mut world, &graph);
    let twice = run(&mut world, &graph);
    assert_eq!(ports(&once), ports(&twice));
    assert_eq!(
        ports(&once),
        [
            ("UREPO_PORT_HUB_API_API".to_owned(), first),
            ("UREPO_PORT_HUB_DB_DB".to_owned(), first + 1),
            ("UREPO_PORT_OTHER_OTHER".to_owned(), first + 2),
            ("UREPO_PORT_PORTAL_WEB".to_owned(), first + 3),
        ]
    );

    let mut projects = stack::PROJECTS;
    projects[3] = (
        "hub/api",
        "[project]\nrequires = [\"hub/db\"]\n[stack]\nports = [\"api\", \"metrics\"]\n",
    );
    stack::write_workspace(&mut world, A, "[\"compose\"]", &projects);
    let changed = stack::load(&mut world, A);
    let after = run(&mut world, &changed);
    assert_eq!(
        ports(&after)[..2],
        [
            ("UREPO_PORT_HUB_API_API".to_owned(), first),
            ("UREPO_PORT_HUB_API_METRICS".to_owned(), first + 1),
        ]
    );
    assert!(
        world
            .files()
            .read("/work/a/.urepo/local/ports.toml")
            .is_none()
    );
}
