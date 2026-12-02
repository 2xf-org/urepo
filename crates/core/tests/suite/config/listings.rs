//! Every listing of the specification loads (W2): Listings 2, 3, 6, 7, 8 and
//! 9, typed in from the PDF under `fixtures/`, and a root file that is also
//! the project of a single-crate repository.

use std::path::{Path, PathBuf};

use crate::support::world::in_world;
use urepo_core::config::{
    Configuration, ExtensionFile, ProjectFile, ReleaseFile, RootFile, TaskEntry,
};
use urepo_core::model::{
    ExtensionName, Gate, Instances, Pattern, PlatformScope, RolloutEntry, Size, Supplier,
    TaskReference, Weekday,
};
use urepo_sys::Sys;

const LISTING_2: &str = include_str!("../../fixtures/listing-2.toml");
const LISTING_3: &str = include_str!("../../fixtures/listing-3.toml");
const LISTING_6: &str = include_str!("../../fixtures/listing-6.toml");
const LISTING_7: &str = include_str!("../../fixtures/listing-7.toml");
const LISTING_8: &str = include_str!("../../fixtures/listing-8.toml");
const LISTING_9: &str = include_str!("../../fixtures/listing-9.toml");
const SINGLE_CRATE: &str = include_str!("../../fixtures/single-crate.toml");

/// The extensions of Table 7.
fn builtins() -> Vec<ExtensionName> {
    ["cargo", "uv", "js", "docker", "compose", "github"]
        .iter()
        .map(|name| name.parse().expect("a valid name"))
        .collect()
}

/// Listing 2 with the contract of Listing 8, as one root file.
fn root_source() -> String {
    format!("{LISTING_2}\n{LISTING_8}")
}

/// Runs `program` on a workspace at `/work/cloud` with a file for every listing.
fn cloud<T>(program: impl AsyncFnOnce(&dyn Sys) -> T) -> T {
    let root = root_source();
    let files = [
        ("/work/cloud/.urepo/urepo.toml", root.as_str()),
        ("/work/cloud/.urepo/releases/prod/hub.toml", LISTING_6),
        ("/work/cloud/.urepo/extensions/cmake.toml", LISTING_9),
        ("/work/cloud/apps/service/hub/api/urepo.toml", LISTING_3),
        ("/work/cloud/apps/service/portal/urepo.toml", LISTING_7),
    ];
    in_world(&files, program)
}

#[test]
fn listing_2_is_a_root_file() {
    let root = RootFile::parse(LISTING_2).unwrap();
    assert_eq!(root.workspace.name.as_str(), "cloud");
    assert_eq!(root.workspace.extensions.as_ref().unwrap().len(), 6);
    assert_eq!(root.store.keep, Some("40GB".parse::<Size>().unwrap()));
    let chain: Vec<&str> = root
        .chain()
        .iter()
        .map(|environment| environment.name.as_str())
        .collect();
    assert_eq!(chain, ["dev", "qa", "prod"]);
}

#[test]
fn listing_3_is_a_project_file() {
    let file = ProjectFile::parse(LISTING_3).unwrap();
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
    assert_eq!(file.releases[0].gates.approvals, Some(1));
}

#[test]
fn listing_2_holds_no_project_tables() {
    assert_eq!(RootFile::parse(LISTING_2).unwrap().project, None);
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
    assert_eq!(project.releases[0].environment.as_str(), "crates");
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
fn listing_6_is_a_release_file() {
    let file =
        ReleaseFile::parse(LISTING_6, "prod".parse().unwrap(), "hub".parse().unwrap()).unwrap();
    assert_eq!(file.commit.as_str(), "7c1e0d4a9b1f");
    assert_eq!(file.requested_by.as_deref(), Some("felipe"));
    assert_eq!(file.overrides, Some(Vec::<Gate>::new()));
}

#[test]
fn listing_7_is_a_release_table() {
    let file = ProjectFile::parse(LISTING_7).unwrap();
    let table = &file.releases[0];
    assert_eq!(
        table.instances,
        Some(Instances::File(PathBuf::from("tools/release/portals.json")))
    );
    let rollout = table.rollout.as_ref().unwrap();
    assert_eq!(rollout[1].instances, [RolloutEntry::Rest]);
    assert_eq!(
        table.before.as_ref().unwrap()[0],
        "hub:pause-portals".parse::<TaskReference>().unwrap()
    );
    let window = table.gates.window.as_ref().unwrap();
    assert_eq!(window.days, [Weekday::Saturday, Weekday::Sunday]);
    assert_eq!(window.zone, "America/New_York");
}

#[test]
fn listing_8_is_a_contract_of_the_root_file() {
    let root = RootFile::parse(&root_source()).unwrap();
    let contract = root.contracts[0].to_contract();
    assert_eq!(contract.name.as_str(), "hub-portal");
    assert_eq!(contract.binds.len(), 2);
    assert_eq!(contract.check.unwrap().to_string(), "hub/api:compatibility");
}

#[test]
fn listing_9_is_an_extension_file() {
    let file = ExtensionFile::parse(LISTING_9).unwrap();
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
        assert_eq!(configuration.releases[0].project.as_str(), "hub");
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
    assert_eq!(workspace.environments[2].gates.approvals, 1);
    assert_eq!(workspace.contracts.len(), 1);
}

#[test]
fn a_release_table_takes_the_environments_gates_it_does_not_replace() {
    let configuration =
        cloud(async |sys| Configuration::load(sys, Path::new("/work/cloud"), &builtins())).unwrap();
    let prod = configuration.workspace().environments[2].clone();
    let file = configuration.check_project(LISTING_3).unwrap();
    let table = file.releases[0].to_release_table(&prod);
    assert_eq!(table.gates.approvers, ["felipe"]);
    assert_eq!(table.gates.after.unwrap().as_str(), "qa");
    assert_eq!(table.instances, Instances::Unnamed);
    assert_eq!(table.rollout[0].instances, [RolloutEntry::Rest]);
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
            Path::new(".urepo/releases/prod/hub.toml"),
            Path::new(".urepo/urepo.toml"),
        ]
    );
}
