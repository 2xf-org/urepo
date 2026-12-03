//! One compose project per worktree: several compose files, files that
//! stacks share, profiles, and `build`, all in one compose call.

use std::path::{Path, PathBuf};

use urepo_core::model::DryRun;
use urepo_core::stack::{StackSpec, Stacks, Volumes};
use urepo_sys::sim::World;

use crate::support::stack::{self, FakeDriver};

const ROOT: &str = "/work/s";

/// `web` and `api` share the root's `compose.yaml`, which has an override
/// file beside it, each with its own profile; `web` requires `api`. `jobs`
/// has two files of its own and builds on `up`.
const SHARING: [(&str, &str); 3] = [
    (
        "web",
        "[project]\nrequires = [\"api\"]\n[stack]\ncompose = \"../compose.yaml\"\nprofiles = [\"web\"]\n",
    ),
    (
        "api",
        "[stack]\ncompose = \"../compose.yaml\"\nprofiles = [\"api\", \"data\"]\nports = [\"api\"]\n",
    ),
    (
        "jobs",
        "[stack]\ncompose = [\"compose.yaml\", \"compose.ci.yaml\"]\nbuild = true\n",
    ),
];

fn sharing_world() -> World {
    let mut world = World::new(3);
    world.set_home_folder(stack::HOME);
    stack::write_workspace(&mut world, ROOT, "[\"compose\"]", &SHARING);
    world
        .files_mut()
        .write(format!("{ROOT}/compose.yaml"), "services: {}\n");
    world
        .files_mut()
        .write(format!("{ROOT}/compose.override.yaml"), "services: {}\n");
    world
}

fn specs(fake: &FakeDriver) -> Vec<StackSpec> {
    fake.specs
        .lock()
        .expect("no test panics while holding the lock")
        .clone()
}

#[test]
fn one_call_reads_every_covered_stacks_files_once_and_their_profiles() {
    let mut world = sharing_world();
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.up(Some("web"), Path::new(ROOT), DryRun::Off).await
        })
        .finished()
        .expect("not killed")
        .expect("up runs");
    assert!(view.failure.is_none());
    let id = view.worktree.identifier.clone();
    assert_eq!(view.worktree.compose_project, format!("urepo-cloud-{id}"));
    let specs = specs(&fake);
    assert_eq!(fake.calls(), ["up api web"]);
    let spec = &specs[0];
    assert_eq!(spec.name, view.worktree.compose_project);
    assert_eq!(spec.folder, Path::new(ROOT));
    assert_eq!(spec.profiles, ["api", "data", "web"]);
    assert_eq!(
        spec.files,
        [PathBuf::from(format!("{ROOT}/compose.yaml"))],
        "compose reads the listed files and no override file"
    );
    assert!(!spec.build);
}

#[test]
fn a_stack_with_its_own_files_joins_the_worktrees_project_and_builds() {
    let mut world = sharing_world();
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.up(Some("jobs"), Path::new(ROOT), DryRun::Off).await
        })
        .finished()
        .expect("not killed")
        .expect("up runs");
    let specs = specs(&fake);
    let jobs = &specs[0];
    assert_eq!(jobs.name, view.worktree.compose_project);
    assert_eq!(
        jobs.files,
        [
            PathBuf::from(format!("{ROOT}/jobs/compose.yaml")),
            PathBuf::from(format!("{ROOT}/jobs/compose.ci.yaml")),
        ]
    );
    assert!(jobs.build);
}

#[test]
fn down_of_every_stack_reads_every_file_and_profile() {
    let mut world = sharing_world();
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.down(None, Volumes::Keep, DryRun::Off).await
        })
        .finished()
        .expect("not killed")
        .expect("down runs");
    assert_eq!(fake.calls(), ["down api jobs web"]);
    let stopped = specs(&fake);
    assert_eq!(stopped[0].profiles, ["api", "data", "web"]);
    assert_eq!(stopped[0].files.len(), 3);
}

#[test]
fn tasks_get_the_worktrees_compose_project_for_each_stack() {
    let mut world = sharing_world();
    let graph = stack::load(&mut world, ROOT);
    let variables = urepo_core::stack::port_variables(&graph).expect("ports assign");
    let web = &variables[&"UREPO_STACK_WEB".parse().expect("a name")];
    let jobs = &variables[&"UREPO_STACK_JOBS".parse().expect("a name")];
    assert_eq!(web, jobs);
    assert!(web.starts_with("urepo-cloud-"), "{web}");
}
