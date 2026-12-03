//! The graph of the `cloud` fixture matches a hand-checked listing, and a
//! second run reuses the extensions' answers (W3, §4.1).

use std::path::Path;

use crate::support::discovery::{self, Fakes};
use crate::support::world;
use urepo_core::config::Configuration;
use urepo_core::graph::{ConfigShowView, Graph, GraphError};
use urepo_core::model::{Origin, ProjectName, TaskAddress};
use urepo_core::{Error, Fault};
use urepo_sys::sim::{Outcome, World};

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
    let root = format!("{}{rest}", discovery::root_file(&["cargo"]));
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

/// The view of `urepo config show` of the world's workspace.
fn config_show(world: &mut World, fakes: &Fakes) -> ConfigShowView {
    let fakes = fakes.clone();
    let outcome = world.run(async move |sys| {
        let configuration = Configuration::load(sys, Path::new(world::ROOT), &Fakes::builtins())?;
        let graph = Graph::load(sys, &configuration, &fakes.registry()).await?;
        Ok::<ConfigShowView, Error>(graph.config_show(&configuration))
    });
    match outcome {
        Outcome::Finished(Ok(view)) => view,
        Outcome::Finished(Err(error)) => panic!("the graph does not load: {error}"),
        Outcome::Killed => panic!("the run was killed"),
    }
}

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

#[test]
fn a_second_run_asks_no_extension_and_spawns_nothing() {
    let (mut world, fakes, first) = cloud();
    assert!(fakes.total() > 0);
    let asked = fakes.total();
    let before = world.trace().len();
    let second = discovery::graph(&mut world, &fakes);
    assert_eq!(fakes.total(), asked, "an extension was asked again");
    let spawned = world.trace().steps()[before..]
        .iter()
        .filter(|step| step.text.starts_with("spawn"))
        .count();
    assert_eq!(spawned, 0, "the second run started a process");
    assert_eq!(second, first);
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
fn touching_a_reported_file_asks_its_extension_again() {
    let (mut world, fakes, _) = cloud();
    let (cargo, js) = (fakes.count("cargo"), fakes.count("js"));
    world::write(
        &mut world,
        &[(
            "Cargo.toml",
            "packages/core: packages/proto\npackages/proto:\npackages/extra:\n",
        )],
    );
    let graph = discovery::graph(&mut world, &fakes);
    assert!(fakes.count("cargo") > cargo, "cargo was not asked again");
    assert_eq!(
        fakes.count("js"),
        js,
        "js was asked although its files are unchanged"
    );
    assert!(graph.project(&name("extra")).is_some());
}

#[test]
fn a_manifest_that_appears_later_asks_again() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[(".urepo/urepo.toml", &discovery::root_file(&["cargo"]))],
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
fn a_new_detection_file_asks_the_local_extension_again() {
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
fn a_changed_schema_or_extension_set_makes_every_answer_stale() {
    let (mut world, mut fakes, _) = cloud();
    let uv = fakes.count("uv");
    fakes.cargo_schema = 2;
    discovery::graph(&mut world, &fakes);
    assert!(
        fakes.count("uv") > uv,
        "a new schema left the answers fresh"
    );

    let uv = fakes.count("uv");
    fakes.enabled = vec!["cargo", "uv", "js", "cmake"];
    discovery::graph(&mut world, &fakes);
    assert_eq!(fakes.count("uv"), uv, "the same set asked again");
    world::write(
        &mut world,
        &[(
            ".urepo/urepo.toml",
            &discovery::root_file(&["uv", "cargo", "js", "cmake"]),
        )],
    );
    fakes.enabled = vec!["uv", "cargo", "js", "cmake"];
    discovery::graph(&mut world, &fakes);
    assert!(
        fakes.count("uv") > uv,
        "a reordered set left the answers fresh"
    );
}

#[test]
fn a_project_at_the_root_takes_the_workspaces_name() {
    let mut world = World::new(1);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &discovery::root_file(&["cargo"])),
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
    let nodes = graph.task_graph(None, Path::new("/work")).unwrap().nodes;
    assert_eq!(nodes.len(), 2);
    assert_eq!(
        graph
            .select_tasks("check", None, Path::new("/work/docs"))
            .unwrap(),
        [address("cloud:check")]
    );
}

#[test]
fn the_views_show_the_root_project_at_dot() {
    let (mut world, fakes, graph) = rooted(ROOT_TASK);
    let show = graph.project_show("cloud").unwrap();
    assert_eq!(show.path, ".");
    assert_eq!(show.tools[&"node".parse().unwrap()].to_string(), "24.18.0");
    let view = config_show(&mut world, &fakes);
    let names: Vec<String> = view
        .projects
        .iter()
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

#[test]
fn the_views_carry_version_one_and_serialize() {
    let (_, _, graph) = cloud();
    let here = Path::new("/work/apps/service/hub");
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

    let task_graph = graph.task_graph(Some("hub/api"), here).unwrap();
    let nodes: Vec<(String, bool)> = task_graph
        .nodes
        .iter()
        .map(|node| (node.task.to_string(), node.selected))
        .collect();
    assert_eq!(nodes[0], ("core:build".to_owned(), false));
    assert!(nodes.contains(&("hub/api:test".to_owned(), true)));
    let edges: Vec<String> = task_graph
        .edges
        .iter()
        .map(|edge| format!("{} -> {}", edge.from, edge.to))
        .collect();
    assert!(edges.contains(&"core:pyext -> hub/api:test".to_owned()));
    assert_eq!(serde_json::to_value(&task_graph).unwrap()["v"], 1);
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
fn adding_a_watched_manifest_in_a_subfolder_invalidates_the_discovery_cache() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use urepo_core::config::Configuration;
    use urepo_core::extension::{
        DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, MessageVersion, ProjectTask,
        Registry, Reply, TasksAnswer, TasksRequest,
    };
    use urepo_core::model::ExtensionName;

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

        fn detect_files(&self) -> &[&str] {
            &["mini.toml"]
        }

        fn discover<'call>(
            &'call self,
            sys: &'call dyn urepo_sys::Sys,
            request: &'call DiscoverRequest,
        ) -> Reply<'call, DiscoverAnswer> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let root = std::path::PathBuf::from(&request.root);
            Box::pin(async move {
                let mut projects = Vec::new();
                let mut read = Vec::new();
                if sys
                    .metadata(&root.join("mini.toml"))
                    .ok()
                    .flatten()
                    .is_some()
                {
                    read.push("mini.toml".to_owned());
                    projects.push(DiscoveredProject {
                        path: ".".to_owned(),
                        depends: Vec::new(),
                        after: Vec::new(),
                    });
                }
                if sys
                    .metadata(&root.join("apps/a/mini.toml"))
                    .ok()
                    .flatten()
                    .is_some()
                {
                    read.push("apps/a/mini.toml".to_owned());
                    projects.push(DiscoveredProject {
                        path: "apps/a".to_owned(),
                        depends: Vec::new(),
                        after: vec![ProjectTask {
                            project: ".".to_owned(),
                            task: "setup".parse().unwrap(),
                        }],
                    });
                }
                Ok(Some(DiscoverAnswer {
                    v: MessageVersion,
                    read,
                    projects,
                }))
            })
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
            let table = urepo_core::config::TaskTable {
                run: vec!["true".to_owned()],
                ..urepo_core::config::TaskTable::default()
            };
            Box::pin(async move {
                Ok(Some(TasksAnswer {
                    v: MessageVersion,
                    tasks: std::collections::BTreeMap::from([(task.parse().unwrap(), table)]),
                }))
            })
        }
    }

    let mut world = World::new(1);
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &discovery::root_file(&["multi"])),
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
                let registry = Registry::new(&[multi], vec![Box::new(ext)]).unwrap();
                Graph::load(sys, &config, &registry).await.unwrap()
            })
            .finished()
            .unwrap()
    };

    let first = load(&mut world);
    assert_eq!(first.projects().count(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Warm load reuses the cached answer.
    let second = load(&mut world);
    assert_eq!(second.projects().count(), 1);
    assert_eq!(calls.load(Ordering::SeqCst), 1);

    // Adding a manifest in a new subfolder invalidates the cache immediately
    // and links `DiscoveredProject.after` onto the member's task.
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
