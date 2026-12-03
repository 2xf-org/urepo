//! `urepo config init` detects extensions and writes the root file and
//! `.urepo`, refusing to overwrite a workspace.

use std::path::{Path, PathBuf};

use crate::support::extension::FakeExtension;
use crate::support::session;
use urepo_core::config::Configuration;
use urepo_core::extension::{Extension, ExtensionCatalog};
use urepo_core::init::{
    ConfigInitRequest, ConfigInitView, FileAction, FileToWrite, InitError, StoreCredentials,
};
use urepo_core::model::{DryRun, ExtensionName, Version};
use urepo_core::session::Session;
use urepo_core::{Error, init};
use urepo_sys::sim::World;

fn name(text: &str) -> ExtensionName {
    text.parse().expect("a valid extension name")
}

fn extensions() -> Vec<Box<dyn Extension>> {
    vec![
        FakeExtension::new("cargo")
            .discovers(&["packages/core", "apps/cli"])
            .boxed(),
        FakeExtension::new("js").discovers_nothing().boxed(),
        FakeExtension::new("uv").discovers(&["tools/py"]).boxed(),
        FakeExtension::new("docker").boxed(),
    ]
}

fn version() -> Version {
    "0.1.0".parse().expect("a valid version")
}

fn init(
    world: &mut World,
    folder: &str,
    files: &[FileToWrite],
    dry_run: DryRun,
) -> Result<ConfigInitView, Error> {
    init_named(world, folder, None, files, dry_run)
}

fn init_named(
    world: &mut World,
    folder: &str,
    workspace_name: Option<&str>,
    files: &[FileToWrite],
    dry_run: DryRun,
) -> Result<ConfigInitView, Error> {
    let version = version();
    let request = ConfigInitRequest {
        name: workspace_name,
        version: &version,
        files,
        dry_run,
    };
    let built_in = |_: &Path| extensions();
    let available = |_: &Configuration| extensions();
    let catalog = ExtensionCatalog {
        built_in_names: &[],
        built_in: &built_in,
        available: &available,
    };
    world
        .run(async |sys| {
            let session = Session::open(sys, Path::new(folder), catalog, session::outside());
            init::workspace(&session, &request).await
        })
        .finished()
        .expect("the run finishes")
}

fn text(world: &mut World, path: &str) -> String {
    let bytes = world.files().read(path).expect("the file exists");
    String::from_utf8(bytes.to_vec()).expect("the file is text")
}

fn paths(world: &mut World) -> Vec<PathBuf> {
    world.files().paths().map(Path::to_path_buf).collect()
}

fn script() -> FileToWrite {
    FileToWrite {
        path: PathBuf::from("urepo"),
        bytes: b"#!/bin/sh\nexec true\n".to_vec(),
        executable: true,
    }
}

#[test]
fn the_root_file_names_the_extensions_that_found_a_project_and_loads() {
    let mut world = World::new(1);
    world.files_mut().create_folder("/work/cloud");
    let view = init(&mut world, "/work/cloud", &[], DryRun::Off).expect("init succeeds");

    let root = text(&mut world, "/work/cloud/.urepo/urepo.toml");
    assert!(root.contains("name       = \"cloud\""), "{root}");
    assert!(root.contains("urepo      = \"0.1.0\""));
    assert!(root.contains("extensions = [\"cargo\", \"uv\"]"));
    assert!(root.contains("roots      = []"));
    let enabled: Vec<(&str, bool)> = view
        .detected
        .iter()
        .map(|found| (found.extension.as_str(), found.enabled))
        .collect();
    assert_eq!(
        enabled,
        [
            ("cargo", true),
            ("js", false),
            ("uv", true),
            ("docker", false)
        ]
    );
    assert_eq!(view.detected[0].projects, ["packages/core", "apps/cli"]);

    let builtins = [name("cargo"), name("uv")];
    let loaded = world
        .run(async |sys| Configuration::load(sys, Path::new("/work/cloud"), &builtins))
        .finished()
        .expect("the run finishes")
        .expect("the written root file loads");
    assert_eq!(loaded.root.workspace.name.as_str(), "cloud");
    assert_eq!(
        loaded.root.workspace.roots.as_deref(),
        Some(&[][..]),
        "roots is written empty"
    );
}

#[test]
fn a_comment_above_the_table_says_what_it_is_for() {
    let mut world = World::new(1);
    init(&mut world, "/work/cloud", &[], DryRun::Off).expect("init succeeds");
    let root = text(&mut world, "/work/cloud/.urepo/urepo.toml");
    assert!(
        root.starts_with(
            "# the root file; marks the workspace and pins the version of urepo it uses\n[workspace]\n"
        ),
        "{root}"
    );
}

#[test]
fn the_urepo_folder_has_its_subfolders_and_a_gitignore_for_machine_state() {
    let mut world = World::new(1);
    init(&mut world, "/work/cloud", &[], DryRun::Off).expect("init succeeds");
    let all = paths(&mut world);
    for folder in [
        "/work/cloud/.urepo/extensions",
        "/work/cloud/.urepo/releases",
    ] {
        assert!(all.contains(&PathBuf::from(folder)), "{folder}");
    }
    assert_eq!(
        text(&mut world, "/work/cloud/.urepo/.gitignore"),
        "local/\n"
    );
}

#[test]
fn the_extra_files_are_written_with_their_executable_bit() {
    let mut world = World::new(1);
    let view = init(&mut world, "/work/cloud", &[script()], DryRun::Off).expect("init succeeds");
    let metadata = world
        .files()
        .metadata("/work/cloud/urepo")
        .expect("the script exists");
    assert!(metadata.executable);
    assert_eq!(
        text(&mut world, "/work/cloud/urepo"),
        "#!/bin/sh\nexec true\n"
    );
    assert!(
        view.entries
            .iter()
            .any(|entry| entry.path == Path::new("urepo") && entry.action == FileAction::Create)
    );
}

/// The check workflow with store keys fails until GitHub has the
/// environments `urepo-trusted` and `urepo-pr`, so init names them; the one
/// with roles needs neither.
#[test]
fn the_check_workflow_with_keys_names_the_environments_to_create() {
    for (credentials, steps) in [(StoreCredentials::Keys, 2), (StoreCredentials::Roles, 0)] {
        let mut world = World::new(1);
        let view = init(
            &mut world,
            "/work/cloud",
            &init::default_files(credentials),
            DryRun::Off,
        )
        .expect("init succeeds");
        assert_eq!(view.github_setup.len(), steps, "{credentials:?}");
    }
    let mut world = World::new(1);
    let view = init(
        &mut world,
        "/work/cloud",
        &init::default_files(StoreCredentials::Keys),
        DryRun::Off,
    )
    .unwrap();
    assert!(view.github_setup[0].contains("`urepo-trusted`"));
    assert!(view.github_setup[1].contains("`urepo-pr`"));
}

#[test]
fn a_dry_run_writes_nothing_and_says_what_a_run_writes() {
    let mut dry = World::new(1);
    dry.files_mut().create_folder("/work/cloud");
    let before = paths(&mut dry);
    let planned =
        init(&mut dry, "/work/cloud", &[script()], DryRun::On).expect("the dry run succeeds");
    assert_eq!(paths(&mut dry), before);

    let mut real = World::new(1);
    real.files_mut().create_folder("/work/cloud");
    let written = init(&mut real, "/work/cloud", &[script()], DryRun::Off).expect("init succeeds");
    assert_eq!(planned.entries, written.entries);
    assert_eq!(planned.detected, written.detected);
    assert!(
        planned
            .entries
            .iter()
            .all(|entry| entry.action == FileAction::Create)
    );
}

#[test]
fn a_folder_with_a_workspace_is_refused_and_left_as_it_is() {
    let mut world = World::new(1);
    let existing = "[workspace]\nname = \"cloud\"\nurepo = \"0.0.9\"\n";
    world
        .files_mut()
        .write("/work/cloud/.urepo/urepo.toml", existing);
    let error = init(&mut world, "/work/cloud", &[], DryRun::Off).expect_err("refused");
    assert!(
        matches!(error, Error::Init(InitError::AlreadyWorkspace { .. })),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "/work/cloud already has a .urepo/urepo.toml with a [workspace] table; init does not overwrite it"
    );
    assert_eq!(text(&mut world, "/work/cloud/.urepo/urepo.toml"), existing);
    assert!(!paths(&mut world).contains(&PathBuf::from("/work/cloud/.urepo/releases")));
}

#[test]
fn a_folder_inside_a_workspace_is_refused() {
    let mut world = World::new(1);
    world.files_mut().write(
        "/work/.urepo/urepo.toml",
        "[workspace]\nname = \"w\"\nurepo = \"0.1.0\"\n",
    );
    world.files_mut().create_folder("/work/apps/api");
    let error = init(&mut world, "/work/apps/api", &[], DryRun::Off).expect_err("refused");
    assert!(
        matches!(error, Error::Init(InitError::InsideWorkspace { .. })),
        "{error}"
    );
}

#[test]
fn a_project_file_is_not_replaced_by_a_root_file() {
    let mut world = World::new(1);
    world
        .files_mut()
        .write("/work/cloud/urepo.toml", "[project]\nname = \"cloud\"\n");
    let error = init(&mut world, "/work/cloud", &[], DryRun::Off).expect_err("refused");
    assert!(
        matches!(error, Error::Init(InitError::ProjectFile { .. })),
        "{error}"
    );
}

#[test]
fn a_folder_name_that_is_not_a_workspace_name_asks_for_one() {
    let mut world = World::new(1);
    let error = init(&mut world, "/work/my cloud", &[], DryRun::Off).expect_err("refused");
    assert!(
        matches!(error, Error::Init(InitError::Name { .. })),
        "{error}"
    );
    let view = init_named(
        &mut world,
        "/work/my cloud",
        Some("cloud"),
        &[],
        DryRun::Off,
    )
    .expect("a name passed is used");
    assert_eq!(view.name, "cloud");
}

#[test]
fn a_file_that_exists_is_left_alone() {
    let mut world = World::new(1);
    world
        .files_mut()
        .write("/work/cloud/.urepo/.gitignore", "local/\ncache/\n");
    let view = init(&mut world, "/work/cloud", &[], DryRun::Off).expect("init succeeds");
    assert_eq!(
        text(&mut world, "/work/cloud/.urepo/.gitignore"),
        "local/\ncache/\n"
    );
    let entry = view
        .entries
        .iter()
        .find(|entry| entry.path == Path::new(".urepo/.gitignore"))
        .expect("the gitignore is listed");
    assert_eq!(entry.action, FileAction::LeaveAlone);
}

#[test]
fn the_view_serializes_with_its_version_first() {
    let mut world = World::new(1);
    let view = init(&mut world, "/work/cloud", &[], DryRun::On).expect("init succeeds");
    let json = serde_json::to_string(&view).expect("the view serializes");
    assert!(json.starts_with("{\"v\":1,\"dry_run\":true"), "{json}");
}
