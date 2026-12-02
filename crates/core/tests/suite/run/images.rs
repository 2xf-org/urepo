//! Images in keys (§7, W9's core half): a task that names an image waits for
//! the task that builds it, and its key holds that task's key.

use urepo_core::graph::Graph;
use urepo_core::model::ImageName;
use urepo_core::run::{TaskRunRequest, TaskState};
use urepo_core::{Error, ExitStatus, Fault};
use urepo_sys::sim::World;

use crate::support::cloud::{self, ROOT_FILE};
use crate::support::loaded::Loaded;
use crate::support::process;
use crate::support::world;

/// Hub's API declares an image; `image-api` stands for the task the
/// `docker` extension supplies, and `test` runs inside the image.
const API: &str = r#"[project]
name = "hub/api"

[image.api]
dockerfile = "Dockerfile"

[task.image-api]
run    = "fake image-api in=Dockerfile in=deps.txt"
inputs = ["Dockerfile", "deps.txt"]

[task.test]
run    = "fake test in=tests.txt"
inputs = ["tests.txt"]
images = ["api"]
"#;

fn world(seed: u64) -> World {
    let mut world = World::new(seed);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", ROOT_FILE),
            ("api/urepo.toml", API),
            ("api/Dockerfile", "FROM base@sha256:1\n"),
            ("api/deps.txt", "requests==2\n"),
            ("api/tests.txt", "test one\n"),
        ],
    );
    process::serve(&mut world);
    world
}

fn load_error(files: &[(&str, &str)]) -> Error {
    let mut world = World::new(1);
    world::write(&mut world, &[(".urepo/urepo.toml", ROOT_FILE)]);
    world::write(&mut world, files);
    let outcome = world.run(async |sys| Loaded::new(sys, Vec::new()).await.err());
    let error = outcome
        .finished()
        .expect("the run is not killed")
        .expect("the graph is refused");
    assert_eq!(error.exit_status(), ExitStatus::Invalid, "{error}");
    error
}

#[test]
fn the_task_that_builds_an_image_runs_first() {
    let mut world = world(1);
    let view = cloud::run(&mut world, "test", &TaskRunRequest::default());
    let tasks: Vec<String> = view
        .tasks
        .iter()
        .map(|report| report.task.to_string())
        .collect();
    assert_eq!(tasks, ["hub/api:image-api", "hub/api:test"]);
    assert!(
        view.tasks
            .iter()
            .all(|report| report.state == TaskState::Ran)
    );
}

/// W9's acceptance: editing a test does not rebuild its image, and editing
/// a dependency rebuilds the image and makes the test stale.
#[test]
fn a_test_edit_keeps_the_image_and_a_dependency_edit_rebuilds_it() {
    let mut world = world(2);
    cloud::run(&mut world, "test", &TaskRunRequest::default());
    world::write(&mut world, &[("api/tests.txt", "test two\n")]);
    let edited_test = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(
        cloud::in_state(&edited_test, TaskState::Ran),
        ["hub/api:test"]
    );
    world::write(&mut world, &[("api/deps.txt", "requests==3\n")]);
    let edited_dependency = cloud::run(&mut world, "test", &TaskRunRequest::default());
    assert_eq!(
        cloud::in_state(&edited_dependency, TaskState::Ran),
        ["hub/api:image-api", "hub/api:test"]
    );
}

#[test]
fn the_graph_finds_the_task_that_builds_an_image() {
    let mut world = world(3);
    let image: ImageName = "api".parse().unwrap();
    let found = world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new()).await.unwrap();
            loaded.graph.image_task(&image)
        })
        .finished()
        .unwrap();
    assert_eq!(
        found.map(|address| address.to_string()).as_deref(),
        Some("hub/api:image-api")
    );
    assert_eq!(Graph::image_task_name(&image).as_str(), "image-api");
}

#[test]
fn a_task_that_names_an_undeclared_image_is_refused() {
    let error = load_error(&[(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.test]\nrun = \"t\"\nimages = [\"missing\"]\n",
    )]);
    assert_eq!(
        error.to_string(),
        "`a:test` names `missing` in `images`, but no project declares [image.missing]"
    );
}

#[test]
fn two_projects_that_declare_one_image_are_refused() {
    let error = load_error(&[
        ("a/urepo.toml", "[project]\nname = \"a\"\n\n[image.web]\n"),
        ("b/urepo.toml", "[project]\nname = \"b\"\n\n[image.web]\n"),
    ]);
    assert_eq!(
        error.to_string(),
        "`a` and `b` both declare the image `web`; image names are unique"
    );
}

#[test]
fn an_image_without_a_task_to_build_it_is_refused() {
    let error = load_error(&[(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[image.web]\n\n[task.test]\nrun = \"t\"\nimages = [\"web\"]\n",
    )]);
    assert_eq!(
        error.to_string(),
        "a task names the image `web` in `images`, but there is no task `a:image-web` to build it; enable the docker extension"
    );
}
