//! The `docker` extension, on simulated project files and Dockerfiles.

use std::path::Path;

use urepo_core::config::TaskTable;
use urepo_core::extension::{Extension, ExtensionError, MessageVersion, TasksAnswer, TasksRequest};
use urepo_core::model::{ExtensionName, Pattern, PlatformScope};
use urepo_ext::Docker;
use urepo_sys::sim::World;

const ROOT: &str = "/work";

fn world() -> World {
    let mut world = World::new(7);
    world.set_variable("PATH", "/usr/bin");
    world
}

fn tasks(
    world: &mut World,
    extension: &dyn Extension,
    project: &str,
) -> Result<Option<TasksAnswer>, ExtensionError> {
    let request = TasksRequest {
        v: MessageVersion,
        project: project.to_owned(),
    };
    world
        .run(async |sys| extension.tasks(sys, &request).await)
        .finished()
        .expect("the run is not killed")
}

fn docker() -> Docker {
    Docker::new(Path::new(ROOT))
}

const WORKSPACE: &str = "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\n";
const REGISTRY: &str = "[store]\nimages = \"registry.test/acme/\"\n";

/// A workspace whose project `hub/backend` declares two images, one with the
/// defaults of Table 11 and one with a Dockerfile, a target and a context.
fn workspace(root_tail: &str) -> World {
    let mut world = world();
    let files = world.files_mut();
    files.write("/work/.urepo/urepo.toml", format!("{WORKSPACE}{root_tail}"));
    files.write(
        "/work/hub/backend/urepo.toml",
        r#"[project]

[image.hub-backend]

[image.hub-backend-test]
dockerfile = "docker/test.Dockerfile"
target     = "test"
context    = ["src/**", "!src/**/*.md"]
"#,
    );
    files.write("/work/hub/backend/Dockerfile", "FROM scratch\n");
    files.write("/work/hub/backend/docker/test.Dockerfile", "FROM scratch\n");
    files.write("/work/hub/backend/README.md", "outside the context");
    files.write("/work/hub/backend/src/main.rs", "inside the context");
    world
}

fn supplied(world: &mut World, project: &str) -> Vec<(String, TaskTable)> {
    tasks(world, &docker(), project)
        .expect("the files are valid")
        .expect("the extension answers")
        .tasks
        .into_iter()
        .map(|(name, table)| (name.to_string(), table))
        .collect()
}

fn named<'tasks>(all: &'tasks [(String, TaskTable)], name: &str) -> &'tasks TaskTable {
    &all.iter()
        .find(|(task, _)| task == name)
        .unwrap_or_else(|| panic!("no task {name}"))
        .1
}

#[test]
fn each_declared_image_is_a_task_named_for_it() {
    let mut world = workspace("");
    let all = supplied(&mut world, "hub/backend");
    let names: Vec<&str> = all.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["image-hub-backend", "image-hub-backend-test"]);
}

#[test]
fn without_a_registry_the_image_is_built_locally_and_its_id_is_the_digest() {
    let mut world = workspace("");
    let all = supplied(&mut world, "hub/backend");
    let task = named(&all, "image-hub-backend");
    assert_eq!(
        task.run,
        [
            "mkdir -p .urepo/local",
            "docker build --iidfile .urepo/local/image-hub-backend.iid -f Dockerfile ../..",
            "docker tag \"$(cat .urepo/local/image-hub-backend.iid)\" urepo/hub-backend:\"$(cut -c8-19 .urepo/local/image-hub-backend.iid)\"",
            "cp .urepo/local/image-hub-backend.iid .urepo/local/image-hub-backend.digest",
        ]
    );
    assert_eq!(
        task.outputs.as_deref(),
        Some(&[".urepo/local/image-hub-backend.digest".to_owned()][..])
    );
}

#[test]
fn an_image_that_exists_on_one_machine_keeps_its_result_local() {
    let mut world = workspace("");
    let all = supplied(&mut world, "hub/backend");
    assert_eq!(named(&all, "image-hub-backend").local, Some(true));
    assert_eq!(
        named(&all, "image-hub-backend").platform,
        Some(PlatformScope::Host)
    );
}

#[test]
fn with_a_registry_the_task_pushes_and_records_the_registry_digest() {
    let mut world = workspace(REGISTRY);
    let all = supplied(&mut world, "hub/backend");
    let task = named(&all, "image-hub-backend-test");
    let tag = "registry.test/acme/hub-backend-test:\"$(cut -c8-19 .urepo/local/image-hub-backend-test.iid)\"";
    assert_eq!(
        task.run,
        [
            "mkdir -p .urepo/local".to_owned(),
            "docker build --iidfile .urepo/local/image-hub-backend-test.iid -f docker/test.Dockerfile --target test .".to_owned(),
            format!("docker tag \"$(cat .urepo/local/image-hub-backend-test.iid)\" {tag}"),
            format!("docker push {tag}"),
            format!(
                "docker image inspect --format '{{{{range .RepoDigests}}}}{{{{println .}}}}{{{{end}}}}' {tag} | grep -F \"registry.test/acme/hub-backend-test@\" | sed 's/.*@//' | head -n 1 > .urepo/local/image-hub-backend-test.digest"
            ),
            "test -s .urepo/local/image-hub-backend-test.digest".to_owned(),
        ]
    );
    assert_eq!(task.local, Some(false));
}

#[test]
fn the_inputs_are_the_context_then_the_dockerfile() {
    let mut world = workspace("");
    let all = supplied(&mut world, "hub/backend");
    let pattern = |text: &str| text.parse::<Pattern>().expect("the test files are valid");
    assert_eq!(
        named(&all, "image-hub-backend").inputs,
        Some(vec![
            Pattern::Project,
            Pattern::Dependencies,
            pattern("Dockerfile")
        ])
    );
    assert_eq!(
        named(&all, "image-hub-backend-test").inputs,
        Some(vec![
            pattern("src/**"),
            pattern("!src/**/*.md"),
            pattern("docker/test.Dockerfile")
        ])
    );
}

#[test]
fn a_file_outside_the_context_is_not_an_input_and_a_file_inside_it_is() {
    let mut world = workspace("");
    let all = supplied(&mut world, "hub/backend");
    let inputs = named(&all, "image-hub-backend-test")
        .inputs
        .clone()
        .expect("the task states its inputs");
    let matches = |file: &str| {
        inputs
            .iter()
            .fold(false, |included, pattern| match pattern {
                Pattern::Include(glob) => {
                    included
                        || globset::Glob::new(glob)
                            .expect("the test files are valid")
                            .compile_matcher()
                            .is_match(file)
                }
                Pattern::Exclude(glob) => {
                    included
                        && !globset::Glob::new(glob)
                            .expect("the test files are valid")
                            .compile_matcher()
                            .is_match(file)
                }
                Pattern::Project
                | Pattern::Dependencies
                | Pattern::RootInclude(_)
                | Pattern::RootExclude(_) => included,
            })
    };
    assert!(matches("src/main.rs"));
    assert!(matches("docker/test.Dockerfile"));
    assert!(!matches("README.md"));
    assert!(!matches("src/notes.md"));
}

#[test]
fn a_context_without_dependencies_is_built_from_the_project_folder() {
    let mut world = workspace("");
    let all = supplied(&mut world, "hub/backend");
    let build = &named(&all, "image-hub-backend-test").run[1];
    assert!(build.ends_with(" ."), "{build}");
}

#[test]
fn a_context_with_a_workspace_root_pattern_is_built_from_the_workspace_root() {
    let mut world = workspace("");
    world.files_mut().write(
        "/work/hub/backend/urepo.toml",
        "[project]\n\n[image.hub-backend]\ncontext = [\".\", \"/compose.yaml\"]\n",
    );
    let all = supplied(&mut world, "hub/backend");
    let build = &named(&all, "image-hub-backend").run[1];
    assert!(build.ends_with(" ../.."), "{build}");
}

#[test]
fn the_root_project_builds_the_images_its_root_file_declares() {
    let mut world = workspace("[project]\n\n[image.site]\ntarget = \"prod\"\n");
    let all = supplied(&mut world, ".");
    assert_eq!(all.len(), 1);
    assert_eq!(
        named(&all, "image-site").run[1],
        "docker build --iidfile .urepo/local/image-site.iid -f Dockerfile --target prod ."
    );
}

#[test]
fn a_project_without_image_tables_gets_no_tasks() {
    let mut world = workspace("");
    world
        .files_mut()
        .write("/work/hub/api/urepo.toml", "[project]\n");
    assert!(supplied(&mut world, "hub/api").is_empty());
}

#[test]
fn a_folder_without_a_project_file_is_not_answered() {
    let mut world = workspace("");
    assert_eq!(
        tasks(&mut world, &docker(), "hub/none").expect("the test files are valid"),
        None
    );
}

#[test]
fn a_project_file_that_does_not_parse_is_an_error_naming_the_file() {
    let mut world = workspace("");
    world
        .files_mut()
        .write("/work/hub/api/urepo.toml", "[image.api\n");
    let error = tasks(&mut world, &docker(), "hub/api").unwrap_err();
    assert!(error.to_string().contains("hub/api/urepo.toml"), "{error}");
}

#[test]
fn a_dockerfile_outside_the_project_folder_is_refused() {
    let mut world = workspace("");
    world.files_mut().write(
        "/work/hub/api/urepo.toml",
        "[image.api]\ndockerfile = \"../Dockerfile\"\n",
    );
    let error = tasks(&mut world, &docker(), "hub/api").unwrap_err();
    assert!(
        error.to_string().contains("`image.api.dockerfile`"),
        "{error}"
    );
}

#[test]
fn the_extension_is_named_docker_and_has_a_schema() {
    let name: ExtensionName = "docker".parse().expect("the test files are valid");
    assert_eq!(docker().name(), &name);
    assert_eq!(docker().schema(), 1);
}

/// The checks that `urepo config check` adds for images.
mod check {
    use urepo_core::check::ProjectChecks;
    use urepo_core::config::Configuration;
    use urepo_core::extension::Registry;
    use urepo_core::graph::Graph;
    use urepo_ext::{available, built_in_names};

    use super::*;

    /// A checked file: its path and the line and message of each problem.
    type Checked = (String, Vec<(Option<usize>, String)>);

    fn checked(world: &mut World, project: &str) -> Vec<Checked> {
        let name = project.parse().expect("valid project name");
        world
            .run(async |sys| {
                let configuration = Configuration::load(sys, Path::new(ROOT), &built_in_names())
                    .expect("the test files are valid");
                let registry = Registry::new(
                    &configuration.workspace().extensions,
                    available(&configuration),
                )
                .expect("the test registry is valid");
                let graph = Graph::load(sys, &configuration, &registry)
                    .await
                    .expect("the test graph loads");
                let loaded = graph.project(&name).expect("the test project exists");
                docker().check(sys, loaded)
            })
            .finished()
            .expect("the test files are valid")
            .expect("the test files are valid")
            .into_iter()
            .map(|file| {
                (
                    file.path.display().to_string(),
                    file.problems
                        .into_iter()
                        .map(|problem| (problem.line, problem.message))
                        .collect(),
                )
            })
            .collect()
    }

    #[test]
    fn a_floating_base_image_is_reported_with_its_file_and_line() {
        let mut world = workspace("");
        world
            .files_mut()
            .write("/work/hub/backend/Dockerfile", "# build\nFROM rust:1.80\n");
        let files = checked(&mut world, "hub/backend");
        assert_eq!(files[0].0, "hub/backend/Dockerfile");
        assert_eq!(files[0].1.len(), 1);
        assert_eq!(files[0].1[0].0, Some(2));
        assert!(files[0].1[0].1.contains("rust:1.80"));
    }

    #[test]
    fn a_digest_folder_that_git_does_not_ignore_is_reported_on_the_project_file() {
        let mut world = workspace("");
        let files = checked(&mut world, "hub/backend");
        let project_file = files
            .iter()
            .find(|(path, _)| path == "hub/backend/urepo.toml")
            .expect("the project file is checked");
        assert!(project_file.1[0].1.contains(".urepo/local"));
    }

    #[test]
    fn a_gitignore_of_the_project_silences_it() {
        let mut world = workspace("");
        world
            .files_mut()
            .write("/work/hub/backend/.gitignore", ".urepo/local/\n");
        let files = checked(&mut world, "hub/backend");
        assert!(
            files
                .iter()
                .all(|(path, _)| path != "hub/backend/urepo.toml")
        );
    }

    #[test]
    fn an_ignored_urepo_folder_silences_it_and_cannot_be_taken_back_inside() {
        let mut world = workspace("");
        world
            .files_mut()
            .write("/work/.gitignore", ".urepo/\n!hub/backend/.urepo/local/\n");
        let files = checked(&mut world, "hub/backend");
        assert!(
            files
                .iter()
                .all(|(path, _)| path != "hub/backend/urepo.toml")
        );
    }

    #[test]
    fn the_exclude_file_silences_it_unless_a_gitignore_takes_it_back() {
        let mut world = workspace("");
        world
            .files_mut()
            .write("/work/.git/info/exclude", "**/.urepo/local/\n");
        let files = checked(&mut world, "hub/backend");
        assert!(
            files
                .iter()
                .all(|(path, _)| path != "hub/backend/urepo.toml")
        );
        world
            .files_mut()
            .write("/work/hub/.gitignore", "!backend/.urepo/local/\n");
        let files = checked(&mut world, "hub/backend");
        assert!(
            files
                .iter()
                .any(|(path, _)| path == "hub/backend/urepo.toml")
        );
    }

    #[test]
    fn a_root_gitignore_for_every_project_silences_it() {
        let mut world = workspace("");
        world
            .files_mut()
            .write("/work/.gitignore", "**/.urepo/local\n");
        let files = checked(&mut world, "hub/backend");
        assert!(
            files
                .iter()
                .all(|(path, _)| path != "hub/backend/urepo.toml")
        );
    }
}

/// Loading a workspace graph with `docker` enabled wires `[image.*]` tasks
/// end-to-end and links tasks that name them in `images`.
mod graph {
    use urepo_core::config::Configuration;
    use urepo_core::extension::Registry;
    use urepo_core::graph::Graph;
    use urepo_core::model::{Origin, TaskAddress};
    use urepo_ext::{available, built_in_names};

    use super::*;

    fn load_graph(world: &mut World) -> Graph {
        world
            .run(async |sys| {
                let configuration = Configuration::load(sys, Path::new(ROOT), &built_in_names())
                    .expect("test configuration is valid");
                let registry = Registry::new(
                    &configuration.workspace().extensions,
                    available(&configuration),
                )
                .expect("test registry is valid");
                Graph::load(sys, &configuration, &registry)
                    .await
                    .expect("test graph loads")
            })
            .finished()
            .expect("the run is not killed")
    }

    #[test]
    fn enabling_docker_synthesizes_image_tasks_and_links_image_dependencies() {
        let mut world = world();
        let files = world.files_mut();
        files.write(
            "/work/.urepo/urepo.toml",
            "[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nextensions = [\"docker\"]\n",
        );
        files.write(
            "/work/hub/backend/urepo.toml",
            "[project]\n\n[image.hub-backend]\n\n[task.test]\nrun = \"pytest\"\nimages = [\"hub-backend\"]\n",
        );
        let graph = load_graph(&mut world);
        let project = graph
            .project(&"hub/backend".parse().expect("valid project name"))
            .expect("project loads");
        assert_eq!(project.origin, Origin::Explicit);
        let builder: TaskAddress = "hub/backend:image-hub-backend"
            .parse()
            .expect("valid task address");
        let test: TaskAddress = "hub/backend:test".parse().expect("valid task address");
        assert!(
            graph.task(&builder).is_some(),
            "docker supplied the image task"
        );
        assert!(
            graph
                .predecessors(&test)
                .expect("test has predecessors")
                .contains(&builder)
        );

        // Editing the project file to add a second image invalidates the cache.
        world.files_mut().write(
            "/work/hub/backend/urepo.toml",
            "[project]\n\n[image.hub-backend]\n\n[image.worker]\n\n[task.test]\nrun = \"pytest\"\nimages = [\"hub-backend\"]\n",
        );
        let updated = load_graph(&mut world);
        let worker: TaskAddress = "hub/backend:image-worker"
            .parse()
            .expect("valid task address");
        assert!(updated.task(&worker).is_some());
    }
}
