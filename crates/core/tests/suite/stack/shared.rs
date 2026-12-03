//! Several compose files, compose's override file, `build`, and stacks that
//! share one compose file and so one compose project.

use std::path::{Path, PathBuf};

use urepo_core::model::DryRun;
use urepo_core::stack::{StackService, StackSpec, Stacks, Volumes};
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

fn spec_of<'specs>(specs: &'specs [StackSpec], project: &str) -> &'specs StackSpec {
    specs
        .iter()
        .find(|spec| spec.project.as_str() == project)
        .unwrap_or_else(|| panic!("no spec of {project}"))
}

#[test]
fn stacks_of_one_compose_file_share_one_compose_project_with_their_own_profiles() {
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
    let shared = format!("urepo-cloud-{id}_cloud");
    let specs = specs(&fake);
    let api = spec_of(&specs, "api");
    let web = spec_of(&specs, "web");
    assert_eq!(api.name, shared);
    assert_eq!(web.name, shared);
    assert_eq!(api.profiles, ["api", "data"]);
    assert_eq!(web.profiles, ["web"]);
    assert_eq!(
        web.files,
        [
            PathBuf::from(format!("{ROOT}/web/../compose.yaml")),
            PathBuf::from(format!("{ROOT}/web/../compose.override.yaml")),
        ],
        "compose's override file follows the listed files"
    );
    assert!(!web.build);
    let started: Vec<String> = fake.calls();
    assert_eq!(started, ["network api", "up api", "up web"]);
}

#[test]
fn a_stack_of_its_own_files_keeps_its_own_compose_project_and_builds() {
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
    let id = view.worktree.identifier.clone();
    let specs = specs(&fake);
    let jobs = spec_of(&specs, "jobs");
    assert_eq!(jobs.name, format!("urepo-cloud-{id}-jobs"));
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
fn down_of_one_project_uses_its_profiles_and_down_of_all_stops_a_shared_project_once() {
    let mut world = sharing_world();
    let graph = stack::load(&mut world, ROOT);
    let one = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &one)?;
            stacks.down(Some("api"), Volumes::Keep, DryRun::Off).await
        })
        .finished()
        .expect("not killed")
        .expect("down runs");
    let stopped = specs(&one);
    assert_eq!(one.calls(), ["down api"]);
    assert_eq!(stopped[0].profiles, ["api", "data"]);

    let all = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &all)?;
            stacks.down(None, Volumes::Keep, DryRun::Off).await
        })
        .finished()
        .expect("not killed")
        .expect("down runs");
    assert_eq!(all.calls(), ["down web", "down jobs"]);
    let stopped = specs(&all);
    assert_eq!(spec_of(&stopped, "web").profiles, ["api", "data", "web"]);
}

#[test]
fn status_lists_a_shared_projects_service_once() {
    let mut world = sharing_world();
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver {
        services: vec![StackService {
            name: "db".to_owned(),
            state: "running".to_owned(),
            health: None,
            addresses: Vec::new(),
        }],
        serving: vec!["api", "web", "jobs"],
        ..FakeDriver::default()
    };
    let view = world
        .run(async |sys| Stacks::new(sys, &graph, &fake)?.status().await)
        .finished()
        .expect("not killed")
        .expect("status runs");
    let listed: Vec<(&str, usize)> = view
        .stacks
        .iter()
        .map(|stack| (stack.project.as_str(), stack.services.len()))
        .collect();
    assert_eq!(listed, [("api", 1), ("jobs", 1), ("web", 0)]);
}

#[test]
fn tasks_get_the_shared_compose_project_of_each_stack() {
    let mut world = sharing_world();
    let graph = stack::load(&mut world, ROOT);
    let variables = world
        .run(async |sys| urepo_core::stack::port_variables(sys, &graph))
        .finished()
        .expect("not killed")
        .expect("ports assign");
    let web = &variables[&"UREPO_STACK_WEB".parse().expect("a name")];
    let api = &variables[&"UREPO_STACK_API".parse().expect("a name")];
    let jobs = &variables[&"UREPO_STACK_JOBS".parse().expect("a name")];
    assert_eq!(web, api);
    assert!(web.ends_with("_cloud"), "{web}");
    assert!(jobs.ends_with("-jobs"), "{jobs}");
}
