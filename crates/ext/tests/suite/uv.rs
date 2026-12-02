//! The `uv` extension, on a simulated uv workspace modelled on the
//! generated Python packages of Bimetal's examples.

use std::path::Path;

use urepo_core::extension::{Extension, ExtensionError, Question};
use urepo_ext::Uv;
use urepo_sys::sim::World;

use crate::support::questions::{ROOT, commands, discover, inputs, tasks, world};

fn uv() -> Uv {
    Uv::new(Path::new(ROOT))
}

/// A project of the workspace: `body` follows its `[project]` table.
fn pyproject(name: &str, body: &str) -> String {
    format!(
        "[build-system]\nrequires = [\"pdm-backend>=2.4.9,<3\"]\nbuild-backend = \"pdm.backend\"\n\n\
         [project]\nname = \"{name}\"\nversion = \"0.1.0\"\nrequires-python = \">=3.11\"\n{body}"
    )
}

/// A workspace of `packages/*` with the member `scratch` excluded and
/// `tmp` ignored by git.
fn workspace() -> World {
    let mut world = world();
    let files = world.files_mut();
    files.write(
        "/work/pyproject.toml",
        "[tool.uv.workspace]\nmembers = [\"packages/*\"]\nexclude = [\"packages/scratch\"]\n",
    );
    files.write("/work/.gitignore", "/packages/tmp/\n*.egg-info\n");
    files.write("/work/uv.lock", "");
    files.write(
        "/work/packages/core/pyproject.toml",
        pyproject("my-core", "dependencies = [\"pyarrow>=16\"]\n"),
    );
    files.write(
        "/work/packages/api/pyproject.toml",
        pyproject(
            "api",
            "dependencies = [\"pydantic>=2.7,<3\", \"My_Core[extra]>=0.1; python_version >= '3.11'\"]\n\n\
             [tool.uv.sources]\nmy-core = { workspace = true }\n\n\
             [tool.pytest.ini_options]\ntestpaths = [\"tests\"]\n\n\
             [tool.ruff]\nline-length = 100\n\n\
             [tool.mypy]\nstrict = true\n\n\
             [tool.pyright]\ntypeCheckingMode = \"strict\"\n",
        ),
    );
    files.write(
        "/work/packages/cli/pyproject.toml",
        pyproject(
            "cli",
            "dependencies = [\"api\"]\n\n[project.optional-dependencies]\nfast = [\"my-core\"]\n\n\
             [tool.uv.sources]\napi = { workspace = true }\nmy-core = [{ workspace = true, marker = \"sys_platform == 'linux'\" }]\n",
        ),
    );
    files.write(
        "/work/packages/data/pyproject.toml",
        pyproject(
            "data",
            "dependencies = [\"my-core\"]\n\n[dependency-groups]\ndev = [\"api\"]\n\n\
             [tool.uv.sources]\napi = { workspace = true }\n",
        ),
    );
    files.write(
        "/work/packages/scratch/pyproject.toml",
        pyproject("scratch", ""),
    );
    files.write("/work/packages/tmp/pyproject.toml", pyproject("tmp", ""));
    files.create_folder("/work/packages/docs");
    world
}

fn found(world: &mut World) -> Vec<(String, Vec<String>)> {
    discover(world, &uv())
        .expect("the manifests are valid")
        .expect("the extension answers")
        .projects
        .into_iter()
        .map(|project| (project.path, project.depends))
        .collect()
}

#[test]
fn the_members_of_the_workspace_are_projects() {
    let mut world = workspace();
    let paths: Vec<String> = found(&mut world)
        .into_iter()
        .map(|(path, _)| path)
        .collect();
    // `scratch` is excluded, `tmp` is ignored by git, and `docs` has no manifest.
    assert_eq!(
        paths,
        [
            "packages/api",
            "packages/cli",
            "packages/core",
            "packages/data"
        ]
    );
}

#[test]
fn a_dependency_with_a_workspace_source_is_an_edge() {
    let mut world = workspace();
    let depends: Vec<(String, Vec<String>)> = found(&mut world);
    let strings = |items: &[&str]| {
        items
            .iter()
            .map(|item| (*item).to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        depends,
        [
            // Names compare as Python compares them: `My_Core` is `my-core`.
            ("packages/api".to_owned(), strings(&["packages/core"])),
            // An optional dependency counts, and so does a source with markers.
            (
                "packages/cli".to_owned(),
                strings(&["packages/api", "packages/core"])
            ),
            ("packages/core".to_owned(), strings(&[])),
            // `data` names `api` in a dependency group only, and has no source for `my-core`.
            ("packages/data".to_owned(), strings(&[])),
        ]
    );
}

#[test]
fn a_root_with_a_project_table_is_a_member_of_its_own_workspace() {
    let mut world = world();
    world.files_mut().write(
        "/work/pyproject.toml",
        pyproject(
            "root",
            "dependencies = [\"api\"]\n\n[tool.uv.sources]\napi = { workspace = true }\n\n\
             [tool.uv.workspace]\nmembers = [\"packages/api\"]\n",
        ),
    );
    world
        .files_mut()
        .write("/work/packages/api/pyproject.toml", pyproject("api", ""));
    let projects = found(&mut world);
    assert_eq!(
        projects,
        [
            (".".to_owned(), vec!["packages/api".to_owned()]),
            ("packages/api".to_owned(), Vec::new()),
        ]
    );
}

#[test]
fn discover_reports_every_file_it_read() {
    let mut world = workspace();
    let answer = discover(&mut world, &uv()).unwrap().unwrap();
    assert_eq!(
        answer.read,
        [
            "pyproject.toml",
            ".gitignore",
            "packages/api/pyproject.toml",
            "packages/cli/pyproject.toml",
            "packages/core/pyproject.toml",
            "packages/data/pyproject.toml",
        ]
    );
}

#[test]
fn a_root_without_a_manifest_has_no_projects() {
    let mut world = world();
    let answer = discover(&mut world, &uv()).unwrap().unwrap();
    assert!(answer.projects.is_empty());
    assert_eq!(
        answer.read,
        ["pyproject.toml"],
        "adding the manifest changes the answer"
    );
}

#[test]
fn a_root_that_is_one_project_is_a_project_at_the_root() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/pyproject.toml", "[project]\nname = \"solo\"\n");
    let answer = discover(&mut world, &uv()).unwrap().unwrap();
    assert_eq!(found(&mut world), [(".".to_owned(), Vec::new())]);
    assert_eq!(answer.read, ["pyproject.toml"]);
}

#[test]
fn a_root_with_neither_a_project_nor_a_workspace_has_no_projects() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/pyproject.toml", "[tool.ruff]\nline-length = 100\n");
    let answer = discover(&mut world, &uv()).unwrap().unwrap();
    assert!(answer.projects.is_empty());
}

#[test]
fn a_manifest_that_does_not_parse_is_an_error_that_names_the_file() {
    let mut world = workspace();
    world
        .files_mut()
        .write("/work/packages/core/pyproject.toml", "[project\n");
    let error = discover(&mut world, &uv()).unwrap_err();
    assert!(
        matches!(
            &error,
            ExtensionError::Failed {
                question: Question::Discover,
                ..
            }
        ),
        "{error}"
    );
    assert!(
        error.to_string().contains("packages/core/pyproject.toml"),
        "{error}"
    );
}

#[test]
fn a_member_glob_that_is_not_a_glob_is_an_error() {
    let mut world = workspace();
    world.files_mut().write(
        "/work/pyproject.toml",
        "[tool.uv.workspace]\nmembers = [\"packages/[\"]\n",
    );
    let error = discover(&mut world, &uv()).unwrap_err();
    assert!(
        error.to_string().contains("`packages/[` is not a glob"),
        "{error}"
    );
}

#[test]
fn a_project_has_the_tasks_it_configures() {
    let mut world = workspace();
    let answer = tasks(&mut world, &uv(), "packages/api").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [
            // Ruff supplies the lint and format checks, and mypy is chosen over pyright when
            // both are configured. Each runs with `--locked`, so it never rewrites uv.lock.
            (
                "format".to_owned(),
                vec!["uv run --locked ruff format --check .".to_owned()]
            ),
            (
                "lint".to_owned(),
                vec!["uv run --locked ruff check .".to_owned()]
            ),
            ("test".to_owned(), vec!["uv run --locked pytest".to_owned()]),
            (
                "types".to_owned(),
                vec!["uv run --locked mypy .".to_owned()]
            ),
        ]
    );
}

#[test]
fn a_tests_folder_is_enough_for_a_test_task() {
    let mut world = workspace();
    assert!(
        tasks(&mut world, &uv(), "packages/core")
            .unwrap()
            .unwrap()
            .tasks
            .is_empty()
    );
    world.files_mut().create_folder("/work/packages/core/tests");
    let answer = tasks(&mut world, &uv(), "packages/core").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [("test".to_owned(), vec!["uv run --locked pytest".to_owned()])]
    );
}

#[test]
fn pyright_and_ty_supply_the_types_task_when_mypy_is_absent() {
    let mut world = world();
    world.files_mut().write(
        "/work/packages/a/pyproject.toml",
        pyproject("a", "\n[tool.pyright]\n"),
    );
    world.files_mut().write(
        "/work/packages/b/pyproject.toml",
        pyproject("b", "\n[tool.ty]\n"),
    );
    let a = tasks(&mut world, &uv(), "packages/a").unwrap().unwrap();
    let b = tasks(&mut world, &uv(), "packages/b").unwrap().unwrap();
    assert_eq!(
        commands(&a),
        [(
            "types".to_owned(),
            vec!["uv run --locked pyright".to_owned()]
        )]
    );
    assert_eq!(
        commands(&b),
        [(
            "types".to_owned(),
            vec!["uv run --locked ty check".to_owned()]
        )]
    );
}

#[test]
fn inputs_add_the_lock_file_and_the_root_manifest() {
    let mut world = workspace();
    let answer = inputs(&mut world, &uv(), "packages/api:test")
        .unwrap()
        .unwrap();
    assert_eq!(answer.files, ["uv.lock", "pyproject.toml"]);
}

#[test]
fn the_extension_has_the_name_and_schema_of_table_7() {
    assert_eq!(uv().name().as_str(), "uv");
    assert_eq!(uv().schema(), 1);
}

#[test]
fn standalone_python_projects_connect_through_relative_path_sources() {
    let mut world = world();
    world.files_mut().write(
        "/work/packages/shared/pyproject.toml",
        pyproject("my-shared", ""),
    );
    world.files_mut().write(
        "/work/apps/api/pyproject.toml",
        pyproject(
            "api",
            "dependencies = [\"my_shared\"]\n\n\
             [tool.uv.sources]\nmy-shared = { path = \"../../packages/shared\", editable = true }\n",
        ),
    );
    world.files_mut().write("/work/apps/api/uv.lock", "");
    world.files_mut().write("/work/packages/shared/uv.lock", "");

    assert_eq!(
        found(&mut world),
        [
            ("apps/api".to_owned(), vec!["packages/shared".to_owned()]),
            ("packages/shared".to_owned(), Vec::new()),
        ]
    );
    let api_inputs = inputs(&mut world, &uv(), "apps/api:test").unwrap().unwrap();
    assert_eq!(api_inputs.files, ["apps/api/uv.lock"]);
}

#[test]
fn a_nested_uv_sub_workspace_expands_members_and_inherits_workspace_sources() {
    let mut world = world();
    world.files_mut().write(
        "/work/services/ml/pyproject.toml",
        "[tool.uv.workspace]\nmembers = [\"packages/*\"]\n\n\
         [tool.uv.sources]\nml-core = { workspace = true }\n",
    );
    world.files_mut().write("/work/services/ml/uv.lock", "");
    world.files_mut().write(
        "/work/services/ml/packages/core/pyproject.toml",
        pyproject("ml-core", ""),
    );
    world.files_mut().write(
        "/work/services/ml/packages/trainer/pyproject.toml",
        pyproject("trainer", "dependencies = [\"ml-core\"]\n"),
    );

    assert_eq!(
        found(&mut world),
        [
            ("services/ml/packages/core".to_owned(), Vec::new()),
            (
                "services/ml/packages/trainer".to_owned(),
                vec!["services/ml/packages/core".to_owned()]
            ),
        ]
    );
    let trainer_inputs = inputs(&mut world, &uv(), "services/ml/packages/trainer:test")
        .unwrap()
        .unwrap();
    assert_eq!(
        trainer_inputs.files,
        ["services/ml/uv.lock", "services/ml/pyproject.toml"]
    );
}

#[test]
fn a_virtual_workspace_root_with_package_false_is_not_a_project() {
    let mut world = world();
    world.files_mut().write(
        "/work/pyproject.toml",
        "[project]\nname = \"workspace\"\nversion = \"0.0.0\"\ndependencies = []\n\n\
         [tool.uv]\npackage = false\n\n\
         [tool.uv.workspace]\nmembers = [\"packages/api\"]\n",
    );
    world
        .files_mut()
        .write("/work/packages/api/pyproject.toml", pyproject("api", ""));
    assert_eq!(found(&mut world), [("packages/api".to_owned(), Vec::new())]);
}
