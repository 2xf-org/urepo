//! Every example file under `fixtures/` loads, and a root file that is also
//! the project of a single-crate repository.

use std::path::{Path, PathBuf};

use crate::support::world::in_world;
use urepo_old_core::config::{Configuration, ExtensionFile, ProjectFile, RootFile, TaskEntry};
use urepo_old_core::model::{ExtensionName, Pattern, PlatformScope, Size, Supplier, TaskReference};
use urepo_sys::Sys;

const CLOUD_ROOT: &str = include_str!("../../fixtures/cloud-root.toml");
const HUB_API: &str = include_str!("../../fixtures/hub-api.toml");
const PORTAL_RELEASE: &str = include_str!("../../fixtures/portal-release.toml");
const CMAKE_EXTENSION: &str = include_str!("../../fixtures/cmake-extension.toml");
const SINGLE_CRATE: &str = include_str!("../../fixtures/single-crate.toml");

/// The built-in extensions.
fn builtins() -> Vec<ExtensionName> {
    ["cargo", "uv", "js", "compose", "github"]
        .iter()
        .map(|name| name.parse().expect("a valid name"))
        .collect()
}

/// Runs `program` on a workspace at `/work/cloud` with a file for every fixture.
fn cloud<T>(program: impl AsyncFnOnce(&dyn Sys) -> T) -> T {
    let files = [
        ("/work/cloud/.urepo/urepo.toml", CLOUD_ROOT),
        ("/work/cloud/.urepo/extensions/cmake.toml", CMAKE_EXTENSION),
        ("/work/cloud/apps/service/hub/api/urepo.toml", HUB_API),
        ("/work/cloud/apps/service/portal/urepo.toml", PORTAL_RELEASE),
    ];
    in_world(&files, program)
}

#[test]
fn the_cloud_root_is_a_root_file() {
    let root = RootFile::parse(CLOUD_ROOT).unwrap();
    assert_eq!(root.workspace.name.as_str(), "cloud");
    assert_eq!(root.store.keep, Some("40GB".parse::<Size>().unwrap()));
    let chain: Vec<&str> = root
        .chain()
        .iter()
        .map(|environment| environment.name.as_str())
        .collect();
    assert_eq!(chain, ["dev", "qa", "prod"]);
}

#[test]
fn hub_api_is_a_project_file() {
    let file = ProjectFile::parse(HUB_API).unwrap();
    assert_eq!(file.project.unwrap().name.unwrap().as_str(), "hub/api");
    let TaskEntry::Defined(test) = &file.tasks[&"test".parse().unwrap()] else {
        panic!("task.test is a table");
    };
    assert_eq!(test.run, ["node tools/testing/python.mjs hub-api"]);
    assert_eq!(
        test.inputs.as_ref().unwrap()[2],
        Pattern::Exclude("docs/**".to_owned())
    );
    let TaskEntry::Defined(seed) = &file.tasks[&"seed".parse().unwrap()] else {
        panic!("task.seed is a table");
    };
    assert_eq!(seed.cache, Some(false));
    assert_eq!(file.stack.unwrap().to_stack().ports.len(), 2);
    assert_eq!(file.releases[0].prepare, Some(Vec::new()));
}

#[test]
fn the_cloud_root_holds_no_project_tables() {
    assert_eq!(RootFile::parse(CLOUD_ROOT).unwrap().project, None);
}

#[test]
fn a_single_crate_root_file_is_a_workspace_and_a_project() {
    let root = RootFile::parse(SINGLE_CRATE).unwrap();
    assert_eq!(root.workspace.name.as_str(), "tally");
    assert_eq!(root.variables.len(), 1);
    let project = root.project.unwrap();
    assert_eq!(project.project, None);
    assert!(project.tools.is_empty() && project.variables.is_empty());
    assert_eq!(project.tasks[&"lint".parse().unwrap()], TaskEntry::Removed);
    let TaskEntry::Defined(test) = &project.tasks[&"test".parse().unwrap()] else {
        panic!("task.test is a table");
    };
    assert_eq!(test.run, ["cargo nextest run"]);
    assert_eq!(project.tasks.len(), 4);
    assert_eq!(
        project.releases[0].environment.as_ref().unwrap().as_str(),
        "crates"
    );
}

#[test]
fn the_root_folder_loads_the_root_files_project_tables() {
    in_world(
        &[("/work/tally/.urepo/urepo.toml", SINGLE_CRATE)],
        async |sys| {
            let configuration =
                Configuration::load(sys, Path::new("/work/tally/src"), &builtins()).unwrap();
            let project = configuration.load_project(sys, Path::new("")).unwrap();
            assert_eq!(project.as_ref(), configuration.root.project.as_ref());
            assert!(project.is_some());
            let dot = configuration.load_project(sys, Path::new(".")).unwrap();
            assert_eq!(dot, project);
            let (files, _) =
                Configuration::check_and_load(sys, Path::new("/work/tally"), &builtins()).unwrap();
            assert!(
                files.iter().all(|file| file.problems.is_empty()),
                "{files:?}"
            );
        },
    )
}

#[test]
fn portal_release_is_a_release_table() {
    let file = ProjectFile::parse(PORTAL_RELEASE).unwrap();
    let table = &file.releases[0];
    assert_eq!(
        table.prepare.as_ref().unwrap()[0],
        "hub:build-portals".parse::<TaskReference>().unwrap()
    );
    assert_eq!(table.runner.as_deref(), Some("ubuntu-24.04"));
    assert!(table.plan.is_some());
}

#[test]
fn cmake_extension_is_an_extension_file() {
    let file = ExtensionFile::parse(CMAKE_EXTENSION).unwrap();
    assert_eq!(file.name.as_str(), "cmake");
    assert_eq!(file.schema, 1);
    assert_eq!(file.detect.unwrap().file, "CMakeLists.txt");
    let build = &file.tasks[&"build".parse().unwrap()];
    let supplier = Supplier::Extension {
        name: file.name.clone(),
        schema: file.schema,
    };
    let task = build.to_task("build".parse().unwrap(), supplier);
    assert_eq!(task.run.len(), 2);
    assert_eq!(task.platform, PlatformScope::Host);
    assert!(task.local);
}

#[test]
fn a_workspace_with_every_listing_loads_from_a_project_folder() {
    cloud(async |sys| {
        let start = Path::new("/work/cloud/apps/service/hub/api");
        let configuration = Configuration::load(sys, start, &builtins()).unwrap();
        assert_eq!(configuration.folder, PathBuf::from("/work/cloud"));
        assert_eq!(configuration.extensions[0].name.as_str(), "cmake");
        let project = configuration
            .load_project(sys, Path::new("apps/service/hub/api"))
            .unwrap();
        assert!(project.unwrap().project.is_some());
        let portal = configuration
            .load_project(sys, Path::new("apps/service/portal"))
            .unwrap();
        assert_eq!(portal.unwrap().releases.len(), 1);
        assert_eq!(
            configuration
                .load_project(sys, Path::new("packages/core"))
                .unwrap(),
            None
        );
    })
}

#[test]
fn the_resolved_workspace_applies_defaults_and_orders_the_chain() {
    let configuration =
        cloud(async |sys| Configuration::load(sys, Path::new("/work/cloud"), &builtins())).unwrap();
    let workspace = configuration.workspace();
    assert_eq!(workspace.store.keep.to_string(), "40GB");
    let names: Vec<&str> = workspace
        .environments
        .iter()
        .map(|environment| environment.name.as_str())
        .collect();
    assert_eq!(names, ["dev", "qa", "prod"]);
    assert!(workspace.environments[0].auto);
    assert_eq!(
        workspace.environments[2].after.as_ref().unwrap().as_str(),
        "qa"
    );
}

#[test]
fn a_release_table_follows_its_environments_after_unless_it_names_its_own() {
    let configuration =
        cloud(async |sys| Configuration::load(sys, Path::new("/work/cloud"), &builtins())).unwrap();
    let prod = configuration.workspace().environments[2].clone();
    let file = configuration.check_project(HUB_API).unwrap();
    let table = file.releases[0].to_release_table(&prod);
    assert_eq!(table.after.unwrap().as_str(), "qa");
    assert_eq!(table.runner, "ubuntu-latest");
    let own = configuration.check_project(PORTAL_RELEASE).unwrap();
    assert_eq!(
        own.releases[0]
            .to_release_table(&prod)
            .after
            .unwrap()
            .as_str(),
        "dev"
    );
}

#[test]
fn every_file_of_the_workspace_passes_its_check() {
    let (files, _) = cloud(async |sys| {
        Configuration::check_and_load(sys, Path::new("/work/cloud"), &builtins())
    })
    .unwrap();
    assert!(
        files.iter().all(|file| file.problems.is_empty()),
        "{files:?}"
    );
    let paths: Vec<&Path> = files.iter().map(|file| file.path.as_path()).collect();
    assert_eq!(
        paths,
        [
            Path::new(".urepo/extensions/cmake.toml"),
            Path::new(".urepo/urepo.toml"),
        ]
    );
}
