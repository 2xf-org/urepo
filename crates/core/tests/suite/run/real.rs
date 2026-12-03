//! The scheduler with the real world: real `sh` commands in a temporary
//! workspace, with a store in the same folder.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests run the scheduler on a real disk"
)]

use std::fs;
use std::path::Path;

use urepo_core::config::Configuration;
use urepo_core::extension::Registry;
use urepo_core::graph::Graph;
use urepo_core::run::{Scheduler, TaskRunRequest, TaskRunView, TaskState, Unobserved};
use urepo_core::store::{Disk, LocalStore, WorkspaceStore};
use urepo_core::tool::{Catalog, Toolbox};
use urepo_sys::Sys;
use urepo_sys::real::Real;

fn run(real: &Real, root: &Path) -> TaskRunView {
    real.block_on(async {
        let configuration = Configuration::load(real, root, &[]).expect("the fixture is valid");
        let registry = Registry::new(&[], Vec::new()).expect("the fixture is valid");
        let graph = Graph::load(real, &configuration, &registry)
            .await
            .expect("the fixture is valid");
        let tools = Toolbox::load(
            real,
            graph.workspace(),
            &configuration.lock,
            Catalog::bundled(),
            real.platform(),
        )
        .expect("the fixture is valid");
        let local = LocalStore::new(Disk::new(real, root.join("store")));
        let store = WorkspaceStore::new(
            real,
            local,
            &graph.workspace().store,
            graph.workspace().main_branch(),
        )
        .expect("the fixture is valid");
        let scheduler = Scheduler::new(&graph, &registry, &tools, &store);
        scheduler
            .task_run(
                real,
                "copy",
                None,
                root,
                &TaskRunRequest::default(),
                &Unobserved,
            )
            .await
            .expect("the fixture is valid")
    })
}

#[test]
fn real_commands_run_once_and_their_outputs_come_back_from_the_store() {
    let real = Real::new().expect("the runtime starts");
    let folder = tempfile::tempdir().unwrap();
    let root = folder.path().canonicalize().unwrap();
    let task = "[task.copy]\nrun = [\"mkdir -p out\", \"cat a.txt > out/copy.txt\"]\noutputs = [\"out/copy.txt\"]\n";
    for project in ["a", "b"] {
        fs::create_dir_all(root.join(project)).unwrap();
        fs::write(
            root.join(project).join("urepo.toml"),
            format!("[project]\nname = \"{project}\"\n\n{task}"),
        )
        .unwrap();
        fs::write(
            root.join(project).join("a.txt"),
            format!("from {project}\n"),
        )
        .unwrap();
    }
    fs::create_dir_all(root.join(".urepo")).unwrap();
    fs::write(
        root.join(".urepo/urepo.toml"),
        "[workspace]\nname = \"tiny\"\nurepo = \"0.1.0\"\n",
    )
    .unwrap();
    fs::write(root.join(".gitignore"), "out/\nstore/\n").unwrap();

    let first = run(&real, &root);
    assert!(
        first
            .tasks
            .iter()
            .all(|report| report.state == TaskState::Ran),
        "{first:#?}"
    );
    assert_eq!(
        fs::read_to_string(root.join("b/out/copy.txt")).unwrap(),
        "from b\n"
    );
    fs::remove_dir_all(root.join("a/out")).unwrap();
    let second = run(&real, &root);
    assert!(
        second
            .tasks
            .iter()
            .all(|report| report.state == TaskState::Current),
        "{second:#?}"
    );
    assert_eq!(
        fs::read_to_string(root.join("a/out/copy.txt")).unwrap(),
        "from a\n"
    );
}
