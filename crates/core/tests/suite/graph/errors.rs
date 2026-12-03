//! Each rule of the graph that a workspace can break is an error that
//! names what breaks it (§4.1, §4.2).

use crate::support::discovery::{self, Fakes};
use crate::support::world;
use urepo_core::{Error, ExitStatus, Fault};
use urepo_sys::sim::World;

/// The error of a workspace that enables `cargo` and holds `files`.
fn error(files: &[(&str, &str)]) -> Error {
    let mut world = World::new(1);
    let root = discovery::root_file(&["cargo"]);
    world::write(&mut world, &[(".urepo/urepo.toml", &root)]);
    world::write(&mut world, files);
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo"];
    discovery::error(&mut world, &fakes)
}

/// The message of that error, which must be the configuration's fault.
fn message(files: &[(&str, &str)]) -> String {
    let error = error(files);
    assert_eq!(error.exit_status(), ExitStatus::Invalid, "{error}");
    error.to_string()
}

#[test]
fn two_projects_with_one_name_name_both_folders() {
    let text = message(&[
        ("a/urepo.toml", "[project]\nname = \"same\"\n"),
        ("b/urepo.toml", "[project]\nname = \"same\"\n"),
    ]);
    assert_eq!(text, "the projects in `a` and `b` are both named `same`");
}

#[test]
fn the_root_project_and_a_nested_project_with_one_name_name_both_folders() {
    let root = format!("{}[project]\n", discovery::root_file(&["cargo"]));
    let text = message(&[
        (".urepo/urepo.toml", root.as_str()),
        ("a/urepo.toml", "[project]\nname = \"cloud\"\n"),
    ]);
    assert_eq!(text, "the projects in `.` and `a` are both named `cloud`");
}

#[test]
fn a_release_table_of_the_root_that_names_no_task_names_its_key() {
    let root = format!(
        "{}[release.prod]\napply = \"deploy\"\nprepare = [\"pause\"]\n",
        discovery::root_file(&["cargo"])
    );
    let text = message(&[(".urepo/urepo.toml", root.as_str())]);
    assert_eq!(
        text,
        "`cloud` names `pause` in `release.prod.prepare`, but there is no such task"
    );
}

#[test]
fn a_depends_entry_that_names_no_project_names_both_sides() {
    let text = message(&[("a/urepo.toml", "[project]\ndepends = [\"ghost\"]\n")]);
    assert_eq!(
        text,
        "`a` names `ghost` in `project.depends`, but no project has that name"
    );
}

#[test]
fn a_requires_entry_that_names_no_project_names_both_sides() {
    let text = message(&[("a/urepo.toml", "[project]\nrequires = [\"ghost\"]\n")]);
    assert_eq!(
        text,
        "`a` names `ghost` in `project.requires`, but no project has that name"
    );
}

#[test]
fn a_manifest_edge_to_a_folder_without_a_project_names_the_extension() {
    let text = message(&[("Cargo.toml", "packages/core: vendor/zlib\n")]);
    assert_eq!(
        text,
        "the extension `cargo` reports that `core` depends on `vendor/zlib`, but that folder holds no project"
    );
}

#[test]
fn a_cycle_of_projects_is_printed() {
    let text = message(&[
        ("a/urepo.toml", "[project]\ndepends = [\"b\"]\n"),
        ("b/urepo.toml", "[project]\ndepends = [\"c\"]\n"),
        ("c/urepo.toml", "[project]\ndepends = [\"a\"]\n"),
    ]);
    assert_eq!(
        text,
        "projects depend on each other in a cycle: a -> b -> c -> a"
    );
}

#[test]
fn a_cycle_of_tasks_is_printed() {
    let text = message(&[(
        "a/urepo.toml",
        "[project]\n[task.x]\nrun = \"x\"\nafter = [\"y\"]\n[task.y]\nrun = \"y\"\nafter = [\"x\"]\n",
    )]);
    assert_eq!(
        text,
        "tasks wait for each other in a cycle: a:x -> a:y -> a:x"
    );
}

#[test]
fn an_after_entry_that_names_no_task_names_the_task_that_refers_to_it() {
    let text = message(&[(
        "a/urepo.toml",
        "[project]\n[task.test]\nrun = \"t\"\nafter = [\"b:build\"]\n",
    )]);
    assert_eq!(
        text,
        "`a:test` names `b:build` in `after`, but there is no such task"
    );
}

#[test]
fn a_release_table_that_names_no_task_names_its_key() {
    let text = message(&[(
        "a/urepo.toml",
        "[project]\n[release.prod]\napply = \"deploy\"\nprepare = [\"pause\"]\n",
    )]);
    assert_eq!(
        text,
        "`a` names `pause` in `release.prod.prepare`, but there is no such task"
    );
}

#[test]
fn a_dependency_without_the_task_is_not_an_error_for_a_caret_reference() {
    let mut world = World::new(1);
    let root = discovery::root_file(&["cargo"]);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", root.as_str()),
            ("lib/urepo.toml", "[project]\n"),
            (
                "app/urepo.toml",
                "[project]\ndepends = [\"lib\"]\n[task.build]\nrun = \"b\"\nafter = [\"^build\"]\n",
            ),
        ],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo"];
    let graph = discovery::graph(&mut world, &fakes);
    let build = "app:build".parse().unwrap();
    assert!(graph.predecessors(&build).unwrap().is_empty());
}

#[test]
fn a_project_file_without_a_project_table_that_nothing_detects_is_an_error() {
    let text = message(&[("a/urepo.toml", "[task.x]\nrun = \"x\"\n")]);
    assert_eq!(
        text,
        "`a/urepo.toml` has no [project] table, and no enabled extension detects its folder"
    );
}

#[test]
fn a_folder_that_gives_no_name_asks_for_one() {
    let text = message(&[("my app/urepo.toml", "[project]\n")]);
    assert!(
        text.starts_with("the project in `my app` needs a name:"),
        "{text}"
    );
}

#[test]
fn every_problem_of_every_project_file_is_reported_together() {
    let text = message(&[
        ("a/urepo.toml", "[project]\nnmae = \"x\"\n"),
        ("b/urepo.toml", "[project]\n[task.t]\nrun = 1\n"),
    ]);
    assert!(
        text.contains("a/urepo.toml") && text.contains("b/urepo.toml"),
        "{text}"
    );
}

#[test]
fn a_folder_outside_the_workspace_in_an_answer_is_the_extensions_fault() {
    let error = error(&[("Cargo.toml", "../elsewhere:\n")]);
    assert_eq!(error.exit_status(), ExitStatus::Failed);
    assert!(
        error
            .to_string()
            .contains("`../elsewhere` is not a folder inside the workspace"),
        "{error}"
    );
}
