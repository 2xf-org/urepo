//! The `cargo` extension, against the recorded output of `cargo metadata` and
//! simulated manifests.

use std::path::Path;

use urepo_core::extension::{Extension, ExtensionError, Question};
use urepo_ext::Cargo;
use urepo_sys::sim::Behaviour;

use crate::support::questions::{ROOT, commands, discover, inputs, tasks, world};

/// The output of `cargo metadata --format-version 1 --no-deps` for a real
/// workspace of four crates; see `tests/fixtures/README.md`.
const METADATA: &str = include_str!("../../fixtures/cargo-metadata.json");

fn cargo() -> Cargo {
    Cargo::new(Path::new(ROOT))
}

/// The `PATH` that `cargo metadata` runs with: the folders a task gets after its tools, rustup's
/// `bin` folder then the system's, ahead of the caller's, where a shim comes first.
const TASK_PATH: &str = "/home/ann/.cargo/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin:\
                         /home/ann/.shims:/usr/bin";

/// A world where `cargo metadata` prints `output` and exits with `status`. The caller's `PATH`
/// puts a shim folder first, which `cargo metadata` must not see.
fn world_with_metadata(status: i32, output: &str, error: &str) -> urepo_sys::sim::World {
    let (output, error) = (output.to_owned(), error.to_owned());
    let mut world = world();
    world.set_variable("PATH", "/home/ann/.shims:/usr/bin");
    world.set_variable("HOME", "/home/ann");
    world.files_mut().write("/work/Cargo.toml", "[workspace]\n");
    world.process(move |invocation| {
        let command = invocation.command;
        let asked = command.program == "cargo"
            && command.arguments == ["metadata", "--format-version", "1", "--no-deps"]
            && invocation.folder() == Path::new(ROOT)
            && invocation.variable("PATH") == Some(TASK_PATH);
        asked.then(|| {
            Behaviour::exit(status)
                .stdout(output.clone())
                .stderr(error.clone())
        })
    });
    world
}

#[test]
fn every_member_is_a_project_at_its_folder() {
    let mut world = world_with_metadata(0, METADATA, "");
    world.files_mut().write("/work/Cargo.lock", "");
    let answer = discover(&mut world, &cargo()).unwrap().unwrap();
    let paths: Vec<&str> = answer
        .projects
        .iter()
        .map(|project| project.path.as_str())
        .collect();
    assert_eq!(
        paths,
        [
            "apps/cli",
            "packages/ir",
            "packages/macros",
            "packages/runtime"
        ]
    );
}

#[test]
fn a_path_dependency_between_members_is_an_edge() {
    let mut world = world_with_metadata(0, METADATA, "");
    let answer = discover(&mut world, &cargo()).unwrap().unwrap();
    let depends: Vec<(&str, Vec<&str>)> = answer
        .projects
        .iter()
        .map(|project| {
            let depends = project.depends.iter().map(String::as_str).collect();
            (project.path.as_str(), depends)
        })
        .collect();
    // `bimetal-cli` depends on `bimetal-ir` twice, as a dependency and as a
    // build dependency, and `bimetal-macros` has a development dependency on
    // `bimetal` that would close a cycle.
    assert_eq!(
        depends,
        [
            ("apps/cli", vec!["packages/ir"]),
            ("packages/ir", vec![]),
            ("packages/macros", vec!["packages/ir"]),
            ("packages/runtime", vec!["packages/ir", "packages/macros"]),
        ]
    );
}

#[test]
fn discover_reports_every_manifest_and_the_lock_file_it_read() {
    let mut world = world_with_metadata(0, METADATA, "");
    world.files_mut().write("/work/Cargo.lock", "");
    let answer = discover(&mut world, &cargo()).unwrap().unwrap();
    assert_eq!(
        answer.read,
        [
            "Cargo.toml",
            "apps/cli/Cargo.toml",
            "packages/ir/Cargo.toml",
            "packages/macros/Cargo.toml",
            "packages/runtime/Cargo.toml",
            "Cargo.lock",
        ]
    );
}

#[test]
fn a_workspace_without_a_root_manifest_has_no_projects() {
    // No process handler: starting `cargo` would fail the test.
    let mut world = world();
    let answer = discover(&mut world, &cargo()).unwrap().unwrap();
    assert!(answer.projects.is_empty());
    assert_eq!(
        answer.read,
        ["Cargo.toml"],
        "adding the manifest changes the answer"
    );
}

#[test]
fn a_failing_cargo_is_an_error_with_its_standard_error() {
    let mut world = world_with_metadata(101, "", "error: failed to parse manifest\n");
    let error = discover(&mut world, &cargo()).unwrap_err();
    assert_eq!(
        error,
        ExtensionError::Failed {
            extension: "cargo".parse().unwrap(),
            question: Question::Discover,
            reason: "error: failed to parse manifest".to_owned(),
        }
    );
}

#[test]
fn output_that_is_not_metadata_is_an_error_that_names_cargo_metadata() {
    let mut world = world_with_metadata(0, "not json", "");
    let error = discover(&mut world, &cargo()).unwrap_err();
    assert!(
        error.to_string().contains("cargo metadata printed"),
        "{error}"
    );
}

#[test]
fn a_crate_has_build_test_lint_and_format_tasks_scoped_to_it() {
    let mut world = world();
    world.files_mut().write(
        "/work/packages/ir/Cargo.toml",
        "[package]\nname = \"bimetal-ir\"\nversion = \"0.1.0\"\n",
    );
    let answer = tasks(&mut world, &cargo(), "packages/ir").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [
            (
                "build".to_owned(),
                vec!["cargo build -p bimetal-ir --locked".to_owned()]
            ),
            (
                "format".to_owned(),
                vec!["cargo fmt -p bimetal-ir --check".to_owned()]
            ),
            (
                "lint".to_owned(),
                vec!["cargo clippy -p bimetal-ir --all-targets --locked -- -D warnings".to_owned()]
            ),
            (
                "test".to_owned(),
                vec!["cargo test -p bimetal-ir --locked".to_owned()]
            ),
        ]
    );
    let test = answer.tasks.values().next().unwrap();
    assert_eq!(
        test.outputs.as_deref(),
        Some(&[][..]),
        "target is not stored (§5.3)"
    );
    assert!(answer.tasks.values().all(|task| task.after.is_none()));
}

#[test]
fn a_root_crate_is_found_at_the_workspace_root() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/Cargo.toml", "[package]\nname = \"solo\"\n");
    let answer = tasks(&mut world, &cargo(), ".").unwrap().unwrap();
    assert_eq!(commands(&answer)[0].1, ["cargo build -p solo --locked"]);
}

#[test]
fn a_virtual_manifest_has_no_tasks() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/Cargo.toml", "[workspace]\nmembers = []\n");
    assert_eq!(tasks(&mut world, &cargo(), ".").unwrap(), None);
}

#[test]
fn a_manifest_that_does_not_parse_is_an_error_that_names_the_file() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/packages/ir/Cargo.toml", "[package\n");
    let error = tasks(&mut world, &cargo(), "packages/ir").unwrap_err();
    assert!(
        error.to_string().contains("packages/ir/Cargo.toml"),
        "{error}"
    );
}

#[test]
fn inputs_add_the_shared_files_that_exist() {
    let mut world = world();
    for file in ["Cargo.lock", "Cargo.toml", "rust-toolchain.toml"] {
        world.files_mut().write(format!("/work/{file}"), "");
    }
    let answer = inputs(&mut world, &cargo(), "packages/ir:test")
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.files,
        ["Cargo.lock", "Cargo.toml", "rust-toolchain.toml"]
    );
    assert!(answer.values.is_empty());
    world.files_mut().write("/work/.cargo/config.toml", "");
    let answer = inputs(&mut world, &cargo(), "packages/ir:test")
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.files.last().map(String::as_str),
        Some(".cargo/config.toml")
    );
}

/// Writes the recorded workspace's crate files into `world`.
fn write_bimetal_files(world: &mut urepo_sys::sim::World) {
    world.files_mut().write("/work/Cargo.toml", "[workspace]\n");
    for (path, text) in [
        (".gitignore", "target/\n"),
        (
            "packages/macros/Cargo.toml",
            "[package]\nname = \"bimetal-macros\"\n\n[dev-dependencies]\nbimetal = { path = \"../runtime\" }\n",
        ),
        ("packages/macros/src/lib.rs", ""),
        (
            "packages/runtime/Cargo.toml",
            "[package]\nname = \"bimetal\"\n",
        ),
        ("packages/runtime/src/lib.rs", ""),
        ("packages/runtime/target/debug/bimetal", ""),
        (
            "packages/ir/Cargo.toml",
            "[package]\nname = \"bimetal-ir\"\n",
        ),
        ("packages/ir/src/lib.rs", ""),
        ("apps/cli/src/main.rs", ""),
    ] {
        world.files_mut().write(format!("/work/{path}"), text);
    }
}

/// The recorded workspace with its crates' files: `bimetal-macros` tests
/// against the runtime `bimetal`, a development dependency that the graph
/// leaves out because the runtime depends on the macros.
fn bimetal_files() -> urepo_sys::sim::World {
    let mut world = world_with_metadata(0, METADATA, "");
    write_bimetal_files(&mut world);
    world
}

#[test]
fn the_tests_of_a_crate_read_its_development_dependencies_and_what_they_depend_on() {
    let mut world = bimetal_files();
    let answer = inputs(&mut world, &cargo(), "packages/macros:test")
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.files,
        [
            "Cargo.toml",
            "packages/ir/Cargo.toml",
            "packages/ir/src/lib.rs",
            "packages/runtime/Cargo.toml",
            "packages/runtime/src/lib.rs",
        ],
        "the runtime and the crate it depends on, without the crate itself or what git ignores"
    );
    let lint = inputs(&mut world, &cargo(), "packages/macros:lint")
        .unwrap()
        .unwrap();
    assert_eq!(lint.files, answer.files);
}

#[test]
fn build_and_format_do_not_read_development_dependencies() {
    let mut world = bimetal_files();
    for task in ["packages/macros:build", "packages/macros:format"] {
        let answer = inputs(&mut world, &cargo(), task).unwrap().unwrap();
        assert_eq!(answer.files, ["Cargo.toml"], "{task}");
    }
}

/// A crate whose development dependencies all come from a registry needs
/// no `cargo metadata`, and adds nothing.
#[test]
fn a_crate_without_member_development_dependencies_adds_nothing() {
    let mut world = bimetal_files();
    let answer = inputs(&mut world, &cargo(), "packages/runtime:test")
        .unwrap()
        .unwrap();
    assert_eq!(answer.files, ["Cargo.toml"]);
}

/// A file added to a development dependency's folder is an input of the
/// next key, since the answer is asked again for every key.
#[test]
fn a_new_file_of_a_development_dependency_is_an_input_at_once() {
    let mut world = bimetal_files();
    world
        .files_mut()
        .write("/work/packages/runtime/src/new.rs", "");
    let answer = inputs(&mut world, &cargo(), "packages/macros:test")
        .unwrap()
        .unwrap();
    assert!(
        answer
            .files
            .contains(&"packages/runtime/src/new.rs".to_owned()),
        "{:?}",
        answer.files
    );
}

#[test]
fn the_extension_has_the_name_and_schema_of_table_7() {
    assert_eq!(cargo().name().as_str(), "cargo");
    assert_eq!(cargo().schema(), 1);
}

#[test]
fn cargo_metadata_is_reused_until_a_manifest_changes() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let mut world = world();
    write_bimetal_files(&mut world);
    world.process(move |invocation| {
        let asked = invocation.command.program == "cargo"
            && invocation.command.arguments == ["metadata", "--format-version", "1", "--no-deps"];
        asked.then(|| {
            counter.fetch_add(1, Ordering::SeqCst);
            Behaviour::exit(0).stdout(METADATA)
        })
    });
    let extension = cargo();
    let first = inputs(&mut world, &extension, "packages/macros:test")
        .unwrap()
        .unwrap();
    let second = inputs(&mut world, &extension, "packages/macros:lint")
        .unwrap()
        .unwrap();
    assert_eq!(first.files, second.files);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Changing a member manifest invalidates the cached metadata.
    world.files_mut().write(
        "/work/packages/runtime/Cargo.toml",
        "[package]\nname = \"bimetal\"\nversion = \"0.2.0\"\n",
    );
    let third = inputs(&mut world, &extension, "packages/macros:test")
        .unwrap()
        .unwrap();
    assert_eq!(third.files, first.files);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
}

#[test]
fn standalone_crates_without_a_root_manifest_connect_across_path_dependencies() {
    let mut world = world();
    world.files_mut().write(
        "/work/apps/billing/Cargo.toml",
        "[package]\nname = \"billing\"\n",
    );
    world.files_mut().write("/work/apps/billing/Cargo.lock", "");
    world.files_mut().write(
        "/work/packages/shared/Cargo.toml",
        "[package]\nname = \"shared\"\n",
    );
    world
        .files_mut()
        .write("/work/packages/shared/Cargo.lock", "");

    let billing_meta = r#"{
        "packages": [{
            "id": "path+file:///work/apps/billing#billing@0.1.0",
            "manifest_path": "/work/apps/billing/Cargo.toml",
            "dependencies": [{
                "path": "/work/packages/shared",
                "kind": null
            }]
        }],
        "workspace_members": ["path+file:///work/apps/billing#billing@0.1.0"],
        "workspace_root": "/work/apps/billing"
    }"#;
    let shared_meta = r#"{
        "packages": [{
            "id": "path+file:///work/packages/shared#shared@0.1.0",
            "manifest_path": "/work/packages/shared/Cargo.toml",
            "dependencies": []
        }],
        "workspace_members": ["path+file:///work/packages/shared#shared@0.1.0"],
        "workspace_root": "/work/packages/shared"
    }"#;

    world.process(move |invocation| {
        if invocation.command.program != "cargo" {
            return None;
        }
        match invocation
            .folder()
            .to_string_lossy()
            .replace('\\', "/")
            .as_str()
        {
            "/work/apps/billing" => Some(Behaviour::exit(0).stdout(billing_meta)),
            "/work/packages/shared" => Some(Behaviour::exit(0).stdout(shared_meta)),
            _ => None,
        }
    });

    let answer = discover(&mut world, &cargo()).unwrap().unwrap();
    let edges: Vec<(&str, Vec<&str>)> = answer
        .projects
        .iter()
        .map(|project| {
            (
                project.path.as_str(),
                project.depends.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        edges,
        [
            ("apps/billing", vec!["packages/shared"]),
            ("packages/shared", vec![]),
        ]
    );
    assert!(answer.read.contains(&"apps/billing/Cargo.toml".to_owned()));
    assert!(answer.read.contains(&"apps/billing/Cargo.lock".to_owned()));
    assert!(
        answer
            .read
            .contains(&"packages/shared/Cargo.toml".to_owned())
    );

    // Enclosing lockfile is hashed for the standalone mini-app.
    let billing_inputs = inputs(&mut world, &cargo(), "apps/billing:build")
        .unwrap()
        .unwrap();
    assert_eq!(billing_inputs.files, ["apps/billing/Cargo.lock"]);
}

#[test]
fn a_sub_workspace_hashes_its_enclosing_manifest_and_lock_file() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/rust-toolchain.toml", "[toolchain]\n");
    world.files_mut().write(
        "/work/services/ledger/Cargo.toml",
        "[workspace]\nmembers = [\"crates/*\"]\n",
    );
    world
        .files_mut()
        .write("/work/services/ledger/Cargo.lock", "");
    world.files_mut().write(
        "/work/services/ledger/crates/api/Cargo.toml",
        "[package]\nname = \"ledger-api\"\n",
    );

    let answer = inputs(&mut world, &cargo(), "services/ledger/crates/api:build")
        .unwrap()
        .unwrap();
    assert_eq!(
        answer.files,
        [
            "rust-toolchain.toml",
            "services/ledger/Cargo.lock",
            "services/ledger/Cargo.toml",
        ]
    );
}
