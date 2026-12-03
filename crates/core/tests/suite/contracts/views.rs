//! `golden/views/<view>.json`: the JSON of every view the core returns,
//! each from the entry function the command calls, over a fixture in the
//! simulator. A view is what `--json` prints, so a renamed field, a new
//! spelling of an enum or a reordered field is a contract change.
//!
//! The views of releases and of the check workflow come from the scenarios
//! of `github.rs`.

use std::path::Path;
use std::sync::Arc;

use serde::Serialize;
use urepo_core::check::Strictness;
use urepo_core::import::ConfigImportRequest;
use urepo_core::init::{ConfigInitRequest, FileToWrite};
use urepo_core::model::{DryRun, Project, ToolName, Version};
use urepo_core::run::{Confirmation, TaskRunRequest, Unobserved};
use urepo_core::stack::{Stacks, Volumes};
use urepo_core::store::{CleanScope, LocalStore};
use urepo_core::tool;
use urepo_core::tool::{Catalog, Shell};
use urepo_core::{Error, import, init};
use urepo_sys::sim::{Outcome, World};

use crate::support::atlas::{self, LINUX};
use crate::support::check;
use crate::support::golden;
use crate::support::session;
use crate::support::stack;
use crate::support::world::{self, ROOT};

/// Compares the pretty JSON of `view` with `golden/views/<name>.json`.
pub(crate) fn golden(name: &str, view: &impl Serialize) {
    let mut text = serde_json::to_string_pretty(view).expect("a view is JSON");
    text.push('\n');
    golden::assert_golden(&format!("views/{name}.json"), &text);
}

fn atlas() -> World {
    atlas::world(1, LINUX, Arc::default())
}

#[test]
fn the_views_of_a_run() {
    let mut world = atlas();
    let dry = TaskRunRequest {
        dry_run: DryRun::On,
        ..TaskRunRequest::default()
    };
    golden("task-run-dry-run", &atlas::run(&mut world, "test", &dry));
    golden(
        "task-run",
        &atlas::run(&mut world, "test", &TaskRunRequest::default()),
    );
    golden(
        "task-run-current",
        &atlas::run(&mut world, "test", &TaskRunRequest::default()),
    );
}

#[test]
fn the_views_that_say_why() {
    let mut world = atlas();
    let why = |world: &mut World, task: &str| {
        world::finished(world.run(async |sys| {
            let loaded = atlas::load(sys).await?;
            let store = loaded.store(sys)?;
            loaded.scheduler(&store).task_why(sys, task).await
        }))
    };
    golden("task-why-waiting", &why(&mut world, "hub:build"));
    golden("task-why-key-unknown", &why(&mut world, "web:bundle"));
    atlas::run_all(&mut world);
    let current = format!(r#""urepo": "{}""#, env!("CARGO_PKG_VERSION"));
    let mut why_current =
        serde_json::to_string_pretty(&why(&mut world, "core:build")).expect("a view is JSON");
    why_current = why_current.replacen(&current, r#""urepo": "<version>""#, 1);
    why_current.push('\n');
    golden::assert_golden("views/task-why-current.json", &why_current);
    world.files_mut().write(
        "/work/packages/core/src/lib.txt",
        "# core\nfn core changed\n",
    );
    world
        .files_mut()
        .write("/work/packages/core/src/new.txt", "new\n");
    world.files_mut().write(
        "/work/packages/core/urepo.toml",
        atlas::ATLAS[3]
            .1
            .replace("LEVEL  = \"debug\"", "LEVEL  = \"info\""),
    );
    golden("task-why-stale", &why(&mut world, "core:build"));
    let status = world::finished(world.run(async |sys| {
        let loaded = atlas::load(sys).await?;
        let store = loaded.store(sys)?;
        loaded
            .scheduler(&store)
            .task_list(sys, None, Path::new(ROOT))
            .await
    }));
    golden("task-status", &status);
}

#[test]
fn the_views_of_the_graph_and_the_configuration() {
    let mut world = atlas();
    let loaded = world::finished(world.run(async |sys| atlas::load(sys).await));
    let graph = &loaded.graph;
    let root = Path::new(ROOT);
    golden(
        "task-graph",
        &graph
            .task_graph(Some("hub"), root)
            .expect("the scenario runs without faults"),
    );
    golden("project-list", &graph.project_list());
    golden(
        "project-show",
        &graph
            .project_show("core")
            .expect("the scenario runs without faults"),
    );
    golden("config-show", &graph.config_show(&loaded.configuration));
}

#[test]
fn the_views_of_the_store() {
    let mut world = atlas();
    atlas::run_all(&mut world);
    let status = world::finished(world.run(async |sys| {
        let loaded = atlas::load(sys).await?;
        let store = loaded.store(sys)?;
        store.status(loaded.graph.workspace().store.keep).await
    }));
    golden("store-status", &status);
    let clean = world::finished(world.run(async |sys| {
        let loaded = atlas::load(sys).await?;
        let store = LocalStore::open(sys)?;
        let keep = loaded.graph.workspace().store.keep;
        store.clean(keep, CleanScope::All, DryRun::On)
    }));
    golden("store-clean-dry-run", &clean);
}

#[test]
fn the_views_of_tools() {
    let mut world = atlas();
    let loaded = world::finished(world.run(async |sys| atlas::load(sys).await));
    let projects: Vec<&Project> = loaded.graph.projects().collect();
    golden(
        "tool-list",
        &tool::list(loaded.graph.workspace(), &projects),
    );
    let install = world::finished(world.run(async |sys| {
        tool::install(
            sys,
            loaded.graph.workspace(),
            &projects,
            Catalog::bundled(),
            DryRun::On,
        )
        .await
    }));
    golden("tool-install-dry-run", &install);
    let lock = world::finished(world.run(async |sys| {
        tool::lock(
            sys,
            loaded.graph.workspace(),
            &projects,
            Catalog::bundled(),
            DryRun::On,
        )
        .await
    }));
    golden("tool-lock-dry-run", &lock);
    let shell = world::finished(world.run(async |sys| {
        let project = loaded
            .graph
            .project(&"py".parse().expect("a name"))
            .expect("the project py");
        tool::shell(sys, &loaded.tools, project, Shell::Posix)
    }));
    golden("tool-shell", &shell);
}

#[test]
fn the_view_of_the_canary() {
    let mut world = atlas();
    atlas::run(&mut world, "build", &TaskRunRequest::default());
    let canary = world::finished(world.run(async |sys| {
        let loaded = atlas::load(sys).await?;
        let store = loaded.store(sys)?;
        loaded
            .scheduler(&store)
            .ci_canary(sys, Confirmation::Ask, &Unobserved)
            .await
    }));
    golden("ci-canary", &canary);
}

fn finished<T>(outcome: Outcome<Result<T, Error>>) -> T {
    outcome
        .finished()
        .expect("the run is not killed")
        .expect("the stacks answer")
}

#[test]
fn the_views_of_stacks() {
    const STACKS: &str = "/work/a";
    let mut world = stack::world(1, &[STACKS]);
    let graph = stack::load(&mut world, STACKS);
    let fake = stack::FakeDriver {
        services: vec![urepo_core::stack::StackService {
            name: "db".to_owned(),
            state: "running".to_owned(),
            health: Some("healthy".to_owned()),
            addresses: vec!["localhost:20001".to_owned()],
        }],
        ..stack::FakeDriver::default()
    };
    let observer = stack::Collected::default();
    let dry = finished(world.run(async |sys| {
        Stacks::new(sys, &graph, &fake)?
            .up(Some("portal"), Path::new(STACKS), DryRun::On)
            .await
    }));
    golden("stack-up-dry-run", &dry);
    let up = finished(world.run(async |sys| {
        Stacks::new(sys, &graph, &fake)?
            .up(Some("hub/db"), Path::new(STACKS), DryRun::Off)
            .await
    }));
    golden("stack-up", &up);
    let status = finished(world.run(async |sys| Stacks::new(sys, &graph, &fake)?.status().await));
    golden("stack-status", &status);
    let logs = finished(world.run(async |sys| {
        Stacks::new(sys, &graph, &fake)?
            .logs("hub/db", &observer, DryRun::Off)
            .await
    }));
    golden("stack-logs", &logs);
    let down = finished(world.run(async |sys| {
        Stacks::new(sys, &graph, &fake)?
            .down(Some("hub/db"), Volumes::DeleteConfirmed, DryRun::Off)
            .await
    }));
    golden("stack-down", &down);
}

#[test]
fn the_views_of_config_check() {
    let mut world = check::world();
    let lenient = check::check(
        &mut world,
        &check::FakeConditions::compliant(),
        check::VERSION,
        Strictness::Lenient,
    );
    golden("config-check", &lenient);
    let mut world = check::world();
    world::write(&mut world, &[("hub/urepo.toml", "[project]\nname = 7\n")]);
    let broken = check::check(
        &mut world,
        &check::FakeConditions::without_token(),
        "0.2.0",
        Strictness::Strict,
    );
    golden("config-check-problems", &broken);
}

#[test]
fn the_views_of_init_and_import() {
    let mut world = World::new(1);
    world
        .files_mut()
        .write("/new/packages/core/src.txt", "fn core\n");
    let version: Version = "0.1.0".parse().expect("a version");
    let files = [FileToWrite {
        path: "urepo".into(),
        bytes: b"#!/bin/sh\n".to_vec(),
        executable: true,
    }];
    let init = world
        .run(async |sys| {
            let request = ConfigInitRequest {
                name: Some("fresh"),
                version: &version,
                files: &files,
                dry_run: DryRun::On,
            };
            init::workspace(&session::at(sys, Path::new("/new")), &request).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("init plans");
    golden("config-init-dry-run", &init);

    let mut world = World::new(1);
    world.files_mut().write(
        "/w/.urepo/urepo.toml",
        "[workspace]\nname = \"w\"\nurepo = \"0.1.0\"\n",
    );
    world.files_mut().write(
        "/w/mise.toml",
        r#"[tools]
node = "24.18.0"
ruby = "3.3.0"

[env]
MODE = "test"

[tasks.build]
description = "Build it"
run = "npm run build"
sources = ["src/**"]
outputs = ["dist/**"]

[tasks.lint]
run = "npm run lint"
depends = ["build"]

[tasks.watch]
run = "npm run watch"
raw = true
"#,
    );
    let tools: Vec<ToolName> = ["node", "python"]
        .iter()
        .map(|name| name.parse().expect("a tool name"))
        .collect();
    let projects: Vec<String> = Vec::new();
    let import = world
        .run(async |sys| {
            let request = ConfigImportRequest {
                projects: &projects,
                folders: &[],
                known_tools: &tools,
                dry_run: DryRun::On,
            };
            import::mise(&session::at(sys, Path::new("/w")), &request)
        })
        .finished()
        .expect("the run is not killed")
        .expect("the import plans");
    golden("config-import-dry-run", &import);
}
