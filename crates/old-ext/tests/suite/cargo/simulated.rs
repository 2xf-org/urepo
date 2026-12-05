//! The `cargo` extension, against the recorded output of `cargo metadata` and
//! simulated manifests.

use std::path::Path;

use urepo_old_core::extension::{Extension, ExtensionError, Question};
use urepo_old_ext::Cargo;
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
fn the_root_and_every_member_are_projects_at_their_folders() {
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
            ".",
            "apps/cli",
            "packages/ir",
            "packages/macros",
            "packages/runtime"
        ]
    );
}

#[test]
fn the_root_depends_on_every_member_and_a_path_dependency_between_members_is_an_edge() {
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
            (
                ".",
                vec![
                    "apps/cli",
                    "packages/ir",
                    "packages/macros",
                    "packages/runtime"
                ]
            ),
            ("apps/cli", vec!["packages/ir"]),
            ("packages/ir", vec![]),
            ("packages/macros", vec!["packages/ir"]),
            ("packages/runtime", vec!["packages/ir", "packages/macros"]),
        ]
    );
}

#[test]
fn a_workspace_without_a_root_manifest_has_no_projects() {
    // No process handler: starting `cargo` would fail the test.
    let mut world = world();
    let answer = discover(&mut world, &cargo()).unwrap().unwrap();
    assert!(answer.projects.is_empty());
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
fn a_workspace_root_has_build_test_lint_and_format_tasks_over_every_crate() {
    let mut world = world();
    world.files_mut().write(
        "/work/Cargo.toml",
        "[workspace]\nmembers = [\"packages/ir\"]\n",
    );
    let answer = tasks(&mut world, &cargo(), ".").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [
            (
                "build".to_owned(),
                vec!["cargo build --workspace --locked".to_owned()]
            ),
            (
                "format".to_owned(),
                vec!["cargo fmt --all --check".to_owned()]
            ),
            (
                "lint".to_owned(),
                vec!["cargo clippy --workspace --all-targets --locked -- -D warnings".to_owned()]
            ),
            (
                "test".to_owned(),
                vec!["cargo test --workspace --locked".to_owned()]
            ),
        ]
    );
    let test = answer.tasks.values().next().unwrap();
    assert_eq!(
        test.outputs.as_deref(),
        Some(&[][..]),
        "target is not stored"
    );
    assert!(answer.tasks.values().all(|task| task.after.is_none()));
    let names = |names: &Option<Vec<urepo_old_core::model::VariableName>>| -> Vec<String> {
        names.iter().flatten().map(ToString::to_string).collect()
    };
    assert!(
        names(&test.ambient).contains(&"RUSTC_WRAPPER".to_owned()),
        "a compile cache reaches Cargo"
    );
    assert_eq!(names(&test.pass), ["RUSTDOCFLAGS", "RUSTFLAGS"]);
}

/// With `default-members`, Cargo builds, tests and lints only those members
/// when no `--workspace` is given.
#[test]
fn a_workspace_with_default_members_runs_cargo_over_them() {
    let mut world = world();
    world.files_mut().write(
        "/work/Cargo.toml",
        "[workspace]\nmembers = [\"apps/cli\", \"packages/ir\"]\n\
         default-members = [\"apps/cli\"]\n",
    );
    let answer = tasks(&mut world, &cargo(), ".").unwrap().unwrap();
    assert_eq!(
        commands(&answer),
        [
            ("build".to_owned(), vec!["cargo build --locked".to_owned()]),
            (
                "format".to_owned(),
                vec!["cargo fmt --all --check".to_owned()]
            ),
            (
                "lint".to_owned(),
                vec!["cargo clippy --all-targets --locked -- -D warnings".to_owned()]
            ),
            ("test".to_owned(), vec!["cargo test --locked".to_owned()]),
        ]
    );
}

/// A member's tasks are its workspace's: it has none of its own.
#[test]
fn a_member_of_a_workspace_has_no_tasks() {
    let mut world = world();
    world.files_mut().write("/work/Cargo.toml", "[workspace]\n");
    world.files_mut().write(
        "/work/packages/ir/Cargo.toml",
        "[package]\nname = \"bimetal-ir\"\nversion = \"0.1.0\"\n",
    );
    assert_eq!(tasks(&mut world, &cargo(), "packages/ir").unwrap(), None);
}

/// A member outside its workspace's folder names the workspace, and has no
/// tasks of its own either.
#[test]
fn a_member_that_names_its_workspace_has_no_tasks() {
    let mut world = world();
    world.files_mut().write(
        "/work/packages/cloud/bindings/Cargo.toml",
        "[package]\nname = \"cloud-bindings\"\nworkspace = \"../../../apps/cloud\"\n",
    );
    assert_eq!(
        tasks(&mut world, &cargo(), "packages/cloud/bindings").unwrap(),
        None
    );
}

/// A crate with no workspace above it is its own workspace.
#[test]
fn a_standalone_crate_has_its_own_tasks() {
    let mut world = world();
    world.files_mut().write(
        "/work/packages/ir/Cargo.toml",
        "[package]\nname = \"bimetal-ir\"\nversion = \"0.1.0\"\n",
    );
    let answer = tasks(&mut world, &cargo(), "packages/ir").unwrap().unwrap();
    assert_eq!(commands(&answer)[0].1, ["cargo build --workspace --locked"]);
}

#[test]
fn a_root_crate_is_found_at_the_workspace_root() {
    let mut world = world();
    world
        .files_mut()
        .write("/work/Cargo.toml", "[package]\nname = \"solo\"\n");
    let answer = tasks(&mut world, &cargo(), ".").unwrap().unwrap();
    assert_eq!(commands(&answer)[0].1, ["cargo build --workspace --locked"]);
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
    let first = discover(&mut world, &extension).unwrap().unwrap();
    let second = discover(&mut world, &extension).unwrap().unwrap();
    assert_eq!(first.projects, second.projects);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Another process reads the answer from .urepo/local/cargo-metadata.json.
    let fresh = cargo();
    discover(&mut world, &fresh).unwrap().unwrap();
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // A changed member manifest makes the next lookup ask again.
    world.files_mut().write(
        "/work/packages/runtime/Cargo.toml",
        "[package]\nname = \"bimetal\"\nversion = \"0.2.0\"\n",
    );
    let third = discover(&mut world, &extension).unwrap().unwrap();
    assert_eq!(third.projects, first.projects);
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
