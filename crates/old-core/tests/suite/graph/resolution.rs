//! The graph of the `cloud` fixture matches a hand-checked listing, and a
//! second run reuses the extensions' answers.

use std::path::Path;

use crate::support::discovery::{self, Fakes};
use crate::support::world;
use urepo_old_core::graph::{Graph, GraphError};
use urepo_old_core::model::{Origin, ProjectName, TaskAddress};
use urepo_old_core::{Error, Fault};
use urepo_sys::sim::World;

const SINGLE_CRATE: &str = include_str!("../../fixtures/single-crate.toml");

/// One line per project: name, folder, origin, the extensions that detect
/// it, its dependencies, and what it requires.
fn projects(graph: &Graph) -> Vec<String> {
    let view = graph.project_list();
    view.projects
        .iter()
        .map(|entry| {
            let project = graph.project(&entry.name).expect("a listed project exists");
            let list = |names: &[ProjectName]| {
                names
                    .iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(",")
            };
            let extensions: Vec<String> =
                entry.extensions.iter().map(ToString::to_string).collect();
            format!(
                "{} | {} | {} | [{}] | depends {} | requires {}",
                entry.name,
                entry.path,
                entry.origin,
                extensions.join(","),
                list(&project.depends),
                list(&project.requires),
            )
        })
        .collect()
}

/// One line per task: its address, who supplied it, and what it waits for.
fn tasks(graph: &Graph) -> Vec<String> {
    graph
        .task_addresses()
        .map(|address| {
            let task = graph.task(address).expect("a listed task exists");
            let before: Vec<String> = graph
                .predecessors(address)
                .expect("a listed task has predecessors")
                .iter()
                .map(ToString::to_string)
                .collect();
            format!(
                "{address} | {} | after {}",
                task.supplier.id(),
                before.join(",")
            )
        })
        .collect()
}

fn name(text: &str) -> ProjectName {
    text.parse().expect("a valid project name")
}

fn address(text: &str) -> TaskAddress {
    text.parse().expect("a valid task address")
}

/// A workspace that enables `cargo`, whose root file holds `rest` after the
/// fixtures' root file, and whose nested project `core` holds one task.
fn rooted(rest: &str) -> (World, Fakes, Graph) {
    let mut world = World::new(1);
    let root = format!("{}{rest}", discovery::root_file());
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", root.as_str()),
            (
                "packages/core/urepo.toml",
                "[project]\n[task.build]\nrun = \"make\"\n",
            ),
        ],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo"];
    let graph = discovery::graph(&mut world, &fakes);
    (world, fakes, graph)
}

/// A root file with one task of the root project.
const ROOT_TASK: &str =
    "\n[task.check]\nrun = \"tools/check.sh\"\ndescription = \"Check the repository\"\n";

fn cloud() -> (World, Fakes, Graph) {
    let mut world = World::new(1);
    discovery::cloud(&mut world);
    let fakes = Fakes::new();
    let graph = discovery::graph(&mut world, &fakes);
    (world, fakes, graph)
}

#[test]
fn the_cloud_fixture_resolves_to_the_hand_checked_projects() {
    let (_, _, graph) = cloud();
    assert_eq!(
        projects(&graph),
        [
            "core | packages/core | cargo | [cargo] | depends proto | requires ",
            "docs | apps/misc/docs | explicit | [] | depends ui | requires ",
            "hub | apps/service/hub | uv | [uv] | depends core | requires ",
            "hub/api | apps/service/hub/api | explicit | [uv] | depends core,hub | requires hub/db",
            "hub/api/client | apps/service/hub/api/client | js | [js] | depends  | requires ",
            "hub/db | apps/service/hub/db | explicit | [] | depends  | requires ",
            "hub/worker | apps/service/hub/worker | uv | [uv] | depends hub/api | requires ",
            "legacy | packages/legacy | explicit | [] | depends  | requires ",
            "portal | apps/service/portal | js | [js] | depends hub/api/client,ui | requires ",
            "proto | packages/proto | cargo | [cargo] | depends  | requires ",
            "tools/sim | tools/sim | cmake | [cmake] | depends  | requires ",
            "ui | packages/ui | js | [js] | depends  | requires ",
        ]
    );
}

#[test]
fn the_cloud_fixture_resolves_to_the_hand_checked_tasks() {
    let (_, _, graph) = cloud();
    assert_eq!(
        tasks(&graph),
        [
            "core:build | cargo | after ",
            "core:format | explicit | after ",
            "core:lint | explicit | after ",
            "core:pyext | explicit | after core:build",
            "core:test | cargo | after core:build",
            "docs:build | explicit | after ui:build",
            "hub:lint | explicit | after ",
            "hub:test | explicit | after core:build,proto:build",
            "hub/api:lint | explicit | after ",
            "hub/api:seed | explicit | after ",
            "hub/api:test | explicit | after core:pyext",
            "hub/api/client:build | js | after ",
            "hub/api/client:test | js | after hub/api/client:build",
            "hub/db:migrate | explicit | after ",
            "hub/worker:test | uv | after ",
            "portal:build | js | after hub/api/client:build,ui:build",
            "portal:test | js | after portal:build",
            "proto:build | cargo | after ",
            "proto:lint | cargo | after ",
            "proto:test | cargo | after proto:build",
            "tools/sim:build | cmake | after ",
            "ui:build | js | after ",
            "ui:test | js | after ui:build",
        ]
    );
}

#[test]
fn a_project_file_keeps_its_tables() {
    let (_, _, graph) = cloud();
    let api = graph.project(&name("hub/api")).unwrap();
    assert_eq!(api.tools[&"python".parse().unwrap()].to_string(), "3.13.2");
    assert_eq!(api.variables[&"HUB_ENVIRONMENT".parse().unwrap()], "test");
    assert!(api.stack.is_some());
    let prod = &api.releases[&"prod".parse().unwrap()];
    assert_eq!(prod.after.as_ref().unwrap().as_str(), "qa");
    let seed = &api.tasks[&"seed".parse().unwrap()];
    assert!(!seed.cache);
}

/// `[workspace] runner` becomes the runner of every task that names none,
/// inferred or explicit; a task's own `runner` stays.
#[test]
fn the_workspace_runner_is_the_default_of_every_task() {
    let mut world = World::new(1);
    discovery::cloud(&mut world);
    let root = discovery::root_file().replace(
        "[workspace]\n",
        "[workspace]\nrunner     = \"ubuntu-8-core\"\n",
    );
    world::write(&mut world, &[(".urepo/urepo.toml", root.as_str())]);
    let graph = discovery::graph(&mut world, &Fakes::new());
    let api = graph.project(&name("hub/api")).unwrap();
    let runner = |task: &str| api.tasks[&task.parse().unwrap()].runner.clone();
    assert_eq!(runner("test").as_deref(), Some("linux-8cpu"));
    assert_eq!(runner("seed").as_deref(), Some("ubuntu-8-core"));
    assert!(
        graph
            .projects()
            .flat_map(|project| project.tasks.values())
            .all(|task| task.runner.is_some()),
        "every task has a runner"
    );
}

#[test]
fn the_first_run_spawns_the_package_manager() {
    let (world, _, _) = cloud();
    assert!(
        world
            .trace()
            .steps()
            .iter()
            .any(|step| step.text.starts_with("spawn"))
    );
}

#[test]
fn a_manifest_that_appears_later_is_found() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[(".urepo/urepo.toml", &discovery::root_file())],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo"];
    let empty = discovery::graph(&mut world, &fakes);
    assert_eq!(empty.projects().count(), 0);
    world::write(&mut world, &[("Cargo.toml", "packages/core:\n")]);
    let graph = discovery::graph(&mut world, &fakes);
    assert!(graph.project(&name("core")).is_some());
}

#[test]
fn a_new_detection_file_is_a_project_of_the_local_extension() {
    let (mut world, fakes, _) = cloud();
    let cmake = fakes.count("cmake");
    world::write(
        &mut world,
        &[("tools/fuzz/CMakeLists.txt", "project(fuzz)\n")],
    );
    let graph = discovery::graph(&mut world, &fakes);
    assert!(fakes.count("cmake") > cmake);
    assert!(graph.task(&address("tools/fuzz:build")).is_some());
}

#[test]
fn a_project_at_the_root_takes_the_workspaces_name() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &discovery::root_file()),
            ("Cargo.toml", ".: packages/core\npackages/core:\n"),
        ],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo"];
    let graph = discovery::graph(&mut world, &fakes);
    let root = graph.project(&name("cloud")).unwrap();
    assert_eq!(root.folder, Path::new(""));
    assert_eq!(root.depends, [name("core")]);
    assert_eq!(graph.project_list().projects[0].path, ".");
    assert_eq!(
        graph.project_at(Path::new("src/main.rs")).unwrap().name,
        name("cloud")
    );
    let nested: Vec<&ProjectName> = graph
        .nested(&name("cloud"))
        .iter()
        .map(|p| &p.name)
        .collect();
    assert_eq!(nested, [&name("core")]);
}

#[test]
fn a_task_in_the_root_file_makes_the_root_a_project() {
    let (_, _, graph) = rooted(ROOT_TASK);
    let root = graph.project(&name("cloud")).unwrap();
    assert_eq!(root.folder, Path::new(""));
    assert_eq!(root.origin, Origin::Explicit);
    assert!(root.tools.is_empty() && root.variables.is_empty());
    assert_eq!(
        tasks(&graph),
        [
            "cloud:check | explicit | after ",
            "core:build | explicit | after "
        ]
    );
    let list = graph.project_list();
    assert_eq!(list.projects[0].path, ".");
    assert_eq!(list.projects[0].origin, Origin::Explicit);
}

#[test]
fn a_root_file_without_project_tables_makes_no_root_project() {
    let (_, _, graph) = rooted("");
    let names: Vec<String> = graph
        .projects()
        .map(|project| project.name.to_string())
        .collect();
    assert_eq!(names, ["core"]);
}

#[test]
fn a_folder_no_project_owns_is_an_error_that_exits_2() {
    let (_, _, graph) = rooted("");
    assert_eq!(
        graph
            .project_of(Path::new("/work/packages/core/src"))
            .map(|project| project.name.to_string()),
        Ok("core".to_owned())
    );
    let error = graph
        .project_of(Path::new("/work/docs"))
        .expect_err("the root is not a project");
    assert_eq!(error.to_string(), "no project owns /work/docs");
    assert_eq!(error.exit_status().code(), 2);
    let outside = graph
        .project_of(Path::new("/elsewhere"))
        .expect_err("the folder is outside the workspace");
    assert!(
        matches!(outside, Error::Graph(GraphError::OutsideWorkspace { .. })),
        "{outside:?}"
    );
}

#[test]
fn the_root_project_takes_the_name_its_project_table_states() {
    let (_, _, graph) = rooted("\n[project]\nname = \"repo\"\n");
    assert_eq!(
        graph.project_at(Path::new("README.md")).unwrap().name,
        name("repo")
    );
    assert!(graph.project(&name("cloud")).is_none());
}

#[test]
fn the_root_project_owns_every_file_no_nested_project_owns() {
    let (_, _, graph) = rooted(ROOT_TASK);
    let owner = |path: &str| graph.project_at(Path::new(path)).unwrap().name.to_string();
    assert_eq!(owner("README.md"), "cloud");
    assert_eq!(owner("docs/guide.md"), "cloud");
    assert_eq!(owner("packages/core/src/lib.rs"), "core");
    let nested: Vec<String> = graph
        .nested(&name("cloud"))
        .iter()
        .map(|project| project.name.to_string())
        .collect();
    assert_eq!(nested, ["core"]);
}

#[test]
fn the_root_project_may_depend_on_a_nested_project() {
    let (_, _, graph) = rooted("\n[project]\ndepends = [\"core\"]\n");
    let root = graph.project(&name("cloud")).unwrap();
    assert_eq!(root.depends, [name("core")]);
    assert_eq!(graph.order(), [name("core"), name("cloud")]);
}

#[test]
fn without_a_target_the_root_folder_selects_the_root_project_and_every_other() {
    let (_, _, graph) = rooted(ROOT_TASK);
    let selected = |current: &str| -> Vec<String> {
        graph
            .select_projects(None, Path::new(current))
            .unwrap()
            .iter()
            .map(|project| project.name.to_string())
            .collect()
    };
    assert_eq!(selected("/work"), ["cloud", "core"]);
    assert_eq!(selected("/work/docs"), ["cloud", "core"]);
    assert_eq!(selected("/work/packages/core"), ["core"]);
    let tasks: Vec<String> = graph
        .select_projects(None, Path::new("/work"))
        .unwrap()
        .iter()
        .flat_map(|project| {
            project
                .tasks
                .keys()
                .map(|task| format!("{}:{task}", project.name))
        })
        .collect();
    assert_eq!(tasks, ["cloud:check", "core:build"]);
    assert_eq!(
        graph
            .select_tasks("check", None, Path::new("/work/docs"))
            .unwrap(),
        [address("cloud:check")]
    );
}

#[test]
fn the_views_show_the_root_project_at_dot() {
    let (_, _, graph) = rooted(ROOT_TASK);
    let show = graph.project_show("cloud").unwrap();
    assert_eq!(show.path, ".");
    assert_eq!(show.tools[&"node".parse().unwrap()].to_string(), "24.18.0");
    let names: Vec<String> = graph
        .projects()
        .map(|project| project.name.to_string())
        .collect();
    assert_eq!(names, ["cloud", "core"]);
}

#[test]
fn a_single_crate_root_file_resolves_with_the_tasks_cargo_infers() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[(".urepo/urepo.toml", SINGLE_CRATE), ("Cargo.toml", ".:\n")],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo"];
    let graph = discovery::graph(&mut world, &fakes);
    let root = graph.project(&name("tally")).unwrap();
    assert_eq!(root.origin.to_string(), "cargo");
    assert_eq!(
        tasks(&graph),
        [
            "tally:build | cargo | after ",
            "tally:docs | explicit | after tally:build",
            "tally:fuzz | explicit | after ",
            "tally:test | explicit | after ",
        ]
    );
    assert_eq!(
        graph.release_address("tally@crates").unwrap().to_string(),
        "tally@crates"
    );
}

#[test]
fn a_file_belongs_to_the_nearest_enclosing_project() {
    let (_, _, graph) = cloud();
    let owner = |path: &str| {
        graph
            .project_at(Path::new(path))
            .map(|project| project.name.to_string())
    };
    assert_eq!(
        owner("apps/service/hub/api/src/main.py").as_deref(),
        Some("hub/api")
    );
    assert_eq!(
        owner("/work/apps/service/hub/api/client/x.ts").as_deref(),
        Some("hub/api/client")
    );
    assert_eq!(owner("apps/service/hub/README.md").as_deref(), Some("hub"));
    assert_eq!(owner("README.md"), None);
    assert_eq!(owner("/elsewhere/file"), None);
    let nested: Vec<String> = graph
        .nested(&name("hub"))
        .iter()
        .map(|project| project.name.to_string())
        .collect();
    assert_eq!(
        nested,
        ["hub/api", "hub/api/client", "hub/db", "hub/worker"]
    );
}

#[test]
fn closures_follow_edges_both_ways() {
    let (_, _, graph) = cloud();
    let names = |set: std::collections::BTreeSet<&ProjectName>| {
        set.into_iter().map(ToString::to_string).collect::<Vec<_>>()
    };
    assert_eq!(
        names(graph.dependencies(&name("hub/worker"))),
        ["core", "hub", "hub/api", "proto"]
    );
    assert_eq!(
        names(graph.dependents(&name("core"))),
        ["hub", "hub/api", "hub/worker"]
    );
    assert_eq!(
        names(graph.dependents(&name("legacy"))),
        Vec::<String>::new()
    );
}

#[test]
fn the_project_order_puts_dependencies_first_and_ties_by_name() {
    let (_, _, graph) = cloud();
    let order: Vec<String> = graph.order().iter().map(ToString::to_string).collect();
    assert_eq!(
        order,
        [
            "hub/api/client",
            "hub/db",
            "legacy",
            "proto",
            "core",
            "hub",
            "hub/api",
            "hub/worker",
            "tools/sim",
            "ui",
            "docs",
            "portal",
        ]
    );
}

#[test]
fn a_task_order_holds_the_tasks_and_what_they_wait_for() {
    let (_, _, graph) = cloud();
    let order: Vec<String> = graph
        .task_order(&[address("hub/api:test"), address("portal:build")])
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(
        order,
        [
            "core:build",
            "core:pyext",
            "hub/api:test",
            "hub/api/client:build",
            "ui:build",
            "portal:build"
        ]
    );
    let dependents: Vec<String> = graph
        .task_dependents(&address("core:build"))
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .collect();
    assert_eq!(dependents, ["core:pyext", "core:test", "hub:test"]);
}

#[test]
fn a_target_selects_a_project_and_every_project_below_it() {
    let (_, _, graph) = cloud();
    let selected = |target: Option<&str>, current: &str| -> Vec<String> {
        graph
            .select_projects(target, Path::new(current))
            .unwrap()
            .iter()
            .map(|project| project.name.to_string())
            .collect()
    };
    let hub = ["hub", "hub/api", "hub/api/client", "hub/db", "hub/worker"];
    assert_eq!(selected(Some("hub"), "/work"), hub);
    assert_eq!(
        selected(None, "/work/apps/service/hub/api/src"),
        ["hub/api", "hub/api/client"]
    );
    assert_eq!(
        selected(None, "/work/apps/service"),
        [
            "hub",
            "hub/api",
            "hub/api/client",
            "hub/db",
            "hub/worker",
            "portal"
        ]
    );
    assert_eq!(selected(None, "/work").len(), 12);
    // A trailing `+` adds every project the selected ones depend on, directly or not.
    assert_eq!(
        selected(Some("hub/api+"), "/work"),
        ["core", "hub", "hub/api", "hub/api/client", "proto"]
    );
    assert!(
        graph
            .select_projects(Some("hu+"), Path::new("/work"))
            .is_err()
    );
    assert!(
        graph
            .select_projects(Some("hu"), Path::new("/work"))
            .is_err()
    );
    assert!(graph.select_projects(None, Path::new("/tmp")).is_err());
}

#[test]
fn a_task_target_names_tasks_by_name_or_address() {
    let (_, _, graph) = cloud();
    let tasks = |task: &str, target: Option<&str>| -> Vec<String> {
        graph
            .select_tasks(task, target, Path::new("/work"))
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect()
    };
    assert_eq!(
        tasks("test", Some("hub")),
        [
            "hub:test",
            "hub/api:test",
            "hub/api/client:test",
            "hub/worker:test"
        ]
    );
    assert_eq!(tasks("hub/api:test", None), ["hub/api:test"]);
    // Names joined by commas select each name's tasks in turn, and a task once.
    assert_eq!(
        tasks("lint,test,lint", Some("hub/api")),
        ["hub/api:lint", "hub/api:test", "hub/api/client:test"]
    );
    assert!(
        graph
            .select_tasks("test,nope", Some("hub"), Path::new("/work"))
            .is_err(),
        "a name that selects nothing is an error"
    );
    let missing = graph
        .select_tasks("deploy", Some("hub"), Path::new("/work"))
        .unwrap_err();
    assert_eq!(
        missing.to_string(),
        "no project in `hub` has a task named `deploy`"
    );
    assert!(
        graph
            .select_tasks("hub/api:test", Some("portal"), Path::new("/work"))
            .is_err()
    );
    assert!(graph.task_address("hub/api:nope").is_err());
}

#[test]
fn a_release_address_needs_a_release_table() {
    let (_, _, graph) = cloud();
    assert_eq!(
        graph.release_address("hub/api@prod").unwrap().to_string(),
        "hub/api@prod"
    );
    let error = graph.release_address("hub@prod").unwrap_err();
    assert_eq!(error.to_string(), "`hub` has no [release.prod] table");
    assert!(graph.release_address("nothing@prod").is_err());
}

/// `[release]` gives the project a release table in each environment, each
/// following its environment's `after`.
#[test]
fn one_release_table_becomes_a_table_in_each_environment() {
    let mut world = World::new(1);
    discovery::cloud(&mut world);
    world::write(
        &mut world,
        &[(
            "apps/site/urepo.toml",
            "[project]\nname = \"site\"\n\n[release]\napply = \"deploy {environment}\"\n",
        )],
    );
    let graph = discovery::graph(&mut world, &Fakes::new());
    let site = graph.project(&name("site")).unwrap();
    let tables: Vec<(String, Option<String>)> = site
        .releases
        .values()
        .map(|table| {
            (
                table.environment.to_string(),
                table.after.as_ref().map(ToString::to_string),
            )
        })
        .collect();
    let expected: Vec<(String, Option<String>)> = vec![
        ("dev".to_owned(), None),
        ("prod".to_owned(), Some("qa".to_owned())),
        ("qa".to_owned(), Some("dev".to_owned())),
    ];
    assert_eq!(tables, expected);
}

#[test]
fn the_views_carry_version_one_and_serialize() {
    let (_, _, graph) = cloud();
    let list = serde_json::to_value(graph.project_list()).unwrap();
    assert_eq!(list["v"], 1);
    assert_eq!(list["projects"][0]["origin"], "cargo");

    let show = graph.project_show("hub/api").unwrap();
    assert_eq!(
        show.dependencies,
        [name("core"), name("hub"), name("proto")]
    );
    assert_eq!(show.dependents, [name("hub/worker")]);
    assert_eq!(show.tools[&"node".parse().unwrap()].to_string(), "24.18.0");
    assert_eq!(serde_json::to_value(&show).unwrap()["v"], 1);

    let worker = graph.project(&name("hub/worker")).unwrap();
    let described: Vec<(String, Option<String>)> = worker
        .tasks
        .values()
        .map(|task| {
            (
                format!("hub/worker:{}", task.name),
                task.description.clone(),
            )
        })
        .collect();
    assert_eq!(
        described,
        [("hub/worker:test".to_owned(), Some("uv test".to_owned()))]
    );

    let waits_for = graph
        .predecessors(&address("hub/api:test"))
        .expect("hub/api:test is a task");
    assert!(waits_for.contains(&address("core:pyext")), "{waits_for:?}");
}

/// A folder whose `.urepo/urepo.toml` has `[workspace]` is another
/// workspace: its project files are not read, a detection file inside it detects nothing, and a
/// project an extension reports inside it is left out.
#[test]
fn a_nested_workspace_adds_nothing_to_the_graph() {
    let (_, _, plain) = cloud();
    let mut world = World::new(1);
    discovery::cloud(&mut world);
    world::write(
        &mut world,
        &[
            (
                "examples/tally/.urepo/urepo.toml",
                "[workspace]\nname = \"tally\"\nurepo = \"0.1.0\"\n",
            ),
            (
                "examples/tally/app/urepo.toml",
                "[project]\nname = \"app\"\n",
            ),
            ("examples/tally/lib/CMakeLists.txt", ""),
            (
                "Cargo.toml",
                "packages/core: packages/proto examples/tally/lib\npackages/proto:\nexamples/tally/lib:\n",
            ),
        ],
    );
    let fakes = Fakes::new();
    let graph = discovery::graph(&mut world, &fakes);
    assert_eq!(projects(&graph), projects(&plain));
}

#[test]
fn a_manifest_in_a_new_subfolder_is_found_by_the_next_load() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use urepo_old_core::config::Configuration;
    use urepo_old_core::extension::{
        DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, ProjectTask, Registry,
        Reply, TasksAnswer, TasksRequest,
    };
    use urepo_old_core::model::ExtensionName;

    struct MultiRoot {
        name: ExtensionName,
        calls: Arc<AtomicUsize>,
    }

    impl Extension for MultiRoot {
        fn name(&self) -> &ExtensionName {
            &self.name
        }

        fn schema(&self) -> u32 {
            1
        }

        fn discover<'call>(
            &'call self,
            sys: &'call dyn urepo_sys::Sys,
            request: &'call DiscoverRequest,
        ) -> Reply<'call, DiscoverAnswer> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let root = Path::new(world::ROOT);
            let projects = request
                .folders
                .iter()
                .filter(|folder| {
                    sys.metadata(&root.join(folder).join("mini.toml"))
                        .ok()
                        .flatten()
                        .is_some()
                })
                .map(|folder| DiscoveredProject {
                    path: if folder.is_empty() {
                        ".".to_owned()
                    } else {
                        folder.clone()
                    },
                    depends: Vec::new(),
                    after: if folder.is_empty() {
                        Vec::new()
                    } else {
                        vec![ProjectTask {
                            project: ".".to_owned(),
                            task: "setup".parse().unwrap(),
                        }]
                    },
                })
                .collect();
            Box::pin(async move { Ok(Some(DiscoverAnswer { projects })) })
        }

        fn tasks<'call>(
            &'call self,
            _: &'call dyn urepo_sys::Sys,
            request: &'call TasksRequest,
        ) -> Reply<'call, TasksAnswer> {
            let task = if request.project == "." {
                "setup"
            } else {
                "build"
            };
            let table = urepo_old_core::config::TaskTable {
                run: vec!["true".to_owned()],
                ..urepo_old_core::config::TaskTable::default()
            };
            Box::pin(async move {
                Ok(Some(TasksAnswer {
                    tasks: std::collections::BTreeMap::from([(task.parse().unwrap(), table)]),
                }))
            })
        }
    }

    let mut world = World::new(1);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &discovery::root_file()),
            ("mini.toml", ""),
        ],
    );
    let calls = Arc::new(AtomicUsize::new(0));
    let load = |world: &mut World| {
        let calls = Arc::clone(&calls);
        world
            .run(async move |sys| {
                let multi: ExtensionName = "multi".parse().unwrap();
                let config =
                    Configuration::load(sys, Path::new(world::ROOT), std::slice::from_ref(&multi))
                        .unwrap();
                let ext = MultiRoot {
                    name: multi.clone(),
                    calls,
                };
                let registry = Registry::new(vec![Box::new(ext)]);
                Graph::load(sys, &config, &registry).await.unwrap()
            })
            .finished()
            .unwrap()
    };

    let first = load(&mut world);
    assert_eq!(first.projects().count(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // A manifest in a new subfolder is among the folders of the next walk,
    // and `DiscoveredProject.after` links onto the member's task.
    world::write(&mut world, &[("apps/a/mini.toml", "")]);
    let third = load(&mut world);
    assert_eq!(calls.load(Ordering::SeqCst), 2);
    assert_eq!(third.projects().count(), 2);
    let build = third.task(&"apps/a:build".parse().unwrap()).unwrap();
    assert_eq!(build.after, ["cloud:setup".parse().unwrap()]);
}

/// Checks that a project file's `[task.N]` without `run` keeps the inferred task's commands and
/// supplier and replaces only the keys it states, here `outputs`.
#[test]
fn a_table_without_run_extends_the_inferred_task() {
    let mut world = World::new(1);
    discovery::cloud(&mut world);
    world::write(
        &mut world,
        &[(
            "packages/proto/urepo.toml",
            "[task.build]\noutputs = [\"gen/**\"]\n",
        )],
    );
    let graph = discovery::graph(&mut world, &Fakes::new());
    let build = graph.task(&address("proto:build")).unwrap();
    assert_eq!(build.run, ["cargo build"]);
    assert_eq!(build.supplier.id(), "cargo");
    assert_eq!(build.outputs, ["gen/**"]);
}

/// Checks that a `[task.N]` without `run` is refused when no extension infers a task of that name
/// to extend, so a forgotten `run` never yields an empty task.
#[test]
fn a_table_without_run_needs_an_inferred_task() {
    let mut world = World::new(1);
    discovery::cloud(&mut world);
    world::write(
        &mut world,
        &[("packages/proto/urepo.toml", "[task.docs]\ncache = false\n")],
    );
    let error = discovery::error(&mut world, &Fakes::new());
    assert!(
        matches!(error, Error::Graph(GraphError::NothingToExtend { .. })),
        "{error}"
    );
}

/// Checks that a folder no project owns takes its tools from the workspace root, so `urepo tool
/// run` and `urepo tool shell` work there, while a project's folder keeps its project.
#[test]
fn a_folder_no_project_owns_uses_the_root_tools() {
    let (_, _, graph) = cloud();
    let owner = graph.tools_owner(Path::new("/work/docs")).unwrap();
    assert_eq!(owner.name.to_string(), graph.workspace().name.to_string());
    assert!(owner.tools.is_empty());
    let core = graph
        .tools_owner(Path::new("/work/packages/core/src"))
        .unwrap();
    assert_eq!(core.name.to_string(), "core");
    assert!(graph.tools_owner(Path::new("/elsewhere")).is_err());
}

#[test]
fn two_extensions_that_infer_one_task_are_an_error_unless_the_project_file_defines_it() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &discovery::root_file()),
            ("Cargo.toml", "packages/core:\n"),
            ("pyproject.toml", "packages/core:\n"),
        ],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo", "uv"];
    let error = discovery::error(&mut world, &fakes);
    assert!(
        matches!(&error, Error::Graph(GraphError::SameTask { first, second, .. })
            if first.as_str() == "cargo" && second.as_str() == "uv"),
        "{error}"
    );

    world::write(
        &mut world,
        &[(
            "packages/core/urepo.toml",
            "[task.test]\nrun = \"make test\"\n\n[task.lint]\nrun = \"make lint\"\n",
        )],
    );
    let graph = discovery::graph(&mut world, &fakes);
    assert_eq!(
        graph.task(&address("core:test")).unwrap().run,
        ["make test"]
    );
    assert_eq!(
        graph.task(&address("core:build")).unwrap().supplier.id(),
        "cargo"
    );
}

/// A member of a workspace that an extension detects has no task of the
/// workspace's: the refusal names the root project's task that runs it.
#[test]
fn a_member_without_the_task_names_the_task_of_its_workspace_root() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &discovery::root_file()),
            ("Cargo.toml", ".: packages/core\npackages/core:\n"),
            ("packages/core/urepo.toml", "[task]\ntest = false\n"),
        ],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo"];
    let graph = discovery::graph(&mut world, &fakes);
    let missing = graph
        .select_tasks("test", Some("core"), Path::new("/work"))
        .unwrap_err();
    assert_eq!(
        missing.to_string(),
        "no project in `core` has a task named `test`; its `cargo` workspace root has \
         `cloud:test`"
    );
}

#[test]
fn removing_a_task_two_extensions_infer_settles_the_conflict() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &discovery::root_file()),
            ("Cargo.toml", "packages/core:\n"),
            ("pyproject.toml", "packages/core:\n"),
            (
                "packages/core/urepo.toml",
                "[task]\ntest = false\nlint = false\n",
            ),
        ],
    );
    let mut fakes = Fakes::new();
    fakes.enabled = vec!["cargo", "uv"];
    let graph = discovery::graph(&mut world, &fakes);
    assert!(graph.task(&address("core:test")).is_none());
    assert!(graph.task(&address("core:lint")).is_none());
    assert_eq!(
        graph.task(&address("core:build")).unwrap().supplier.id(),
        "cargo"
    );
}
