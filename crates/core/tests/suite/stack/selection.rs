//! Which stacks `up` and `down` cover, in what order.

use std::path::Path;

use urepo_core::model::DryRun;
use urepo_core::stack::{StackError, Stacks, Volumes};
use urepo_core::{Error, Fault};

use urepo_sys::sim::World;

use crate::support::stack::{self, FakeDriver};

const ROOT: &str = "/work/a";

fn started(fake: &FakeDriver) -> Vec<String> {
    fake.calls()
        .into_iter()
        .filter_map(|call| call.strip_prefix("up ").map(str::to_owned))
        .collect()
}

#[test]
fn up_starts_the_target_what_is_under_it_and_what_they_require_in_order() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks
                .up(Some("portal"), Path::new(ROOT), DryRun::Off)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        started(&fake),
        ["portal", "hub/db", "hub/api", "portal/web"],
        "`other` is not reached, and `portal/shared` has no stack"
    );
    let order: Vec<String> = view
        .stacks
        .iter()
        .map(|stack| stack.project.to_string())
        .collect();
    assert_eq!(order, ["portal", "hub/db", "hub/api", "portal/web"]);
}

#[test]
fn up_follows_only_the_stacks_the_target_selected() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let view = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks
                .up(Some("portal"), Path::new(ROOT), DryRun::Off)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    let followed: Vec<String> = view.followed().iter().map(ToString::to_string).collect();
    assert_eq!(followed, ["portal", "portal/web"]);
}

#[test]
fn a_project_without_a_stack_is_skipped_though_its_requirements_count() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks
                .up(Some("portal/shared"), Path::new(ROOT), DryRun::Off)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(started(&fake), ["hub/db", "hub/api"]);
}

#[test]
fn without_a_target_up_covers_the_project_of_the_current_folder() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            let current = Path::new("/work/a/hub/api");
            stacks.up(None, current, DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(started(&fake), ["hub/db", "hub/api"]);
}

#[test]
fn a_target_whose_projects_have_no_stack_anywhere_is_an_error() {
    let mut world = World::new(1);
    world.set_home_folder(stack::HOME);
    stack::write_workspace(&mut world, ROOT, "[\"compose\"]", &[("lib", "")]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let error = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.up(Some("lib"), Path::new(ROOT), DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "no project in `lib` or among the projects it requires has a [stack] table"
    );
    assert_eq!(error.exit_status().code(), 2);
}

#[test]
fn projects_that_require_each_other_are_an_error_that_names_the_cycle() {
    let mut world = World::new(1);
    world.set_home_folder(stack::HOME);
    let projects = [
        ("a", "[project]\nrequires = [\"b\"]\n[stack]\n"),
        ("b", "[project]\nrequires = [\"a\"]\n[stack]\n"),
    ];
    stack::write_workspace(&mut world, ROOT, "[\"compose\"]", &projects);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    let error = world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.up(Some("a"), Path::new(ROOT), DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        matches!(&error, Error::Stack(StackError::RequiresCycle { cycle }) if cycle.len() == 3),
        "{error}"
    );
}

#[test]
fn a_workspace_without_the_compose_extension_cannot_run_stacks() {
    let mut world = World::new(1);
    stack::write_workspace(&mut world, ROOT, "[]", &stack::PROJECTS);
    let graph = {
        let configuration = world
            .run(async |sys| {
                urepo_core::config::Configuration::load(
                    sys,
                    Path::new(ROOT),
                    &[stack::name("compose")],
                )
            })
            .finished()
            .unwrap()
            .unwrap();
        let registry = urepo_core::extension::Registry::new(&[], Vec::new()).unwrap();
        world
            .run(async |sys| urepo_core::graph::Graph::load(sys, &configuration, &registry).await)
            .finished()
            .unwrap()
            .unwrap()
    };
    let fake = FakeDriver::default();
    let error = world
        .run(async |sys| Stacks::new(sys, &graph, &fake).map(|_| ()))
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "stacks need the compose extension; add `compose` to `extensions` in .urepo/urepo.toml"
    );
    assert_eq!(error.exit_status().code(), 2);
}

#[test]
fn down_without_a_target_stops_every_stack_requirers_first() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks.down(None, Volumes::Keep, DryRun::Off).await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        fake.calls(),
        [
            "down portal/web",
            "down portal",
            "down other",
            "down hub/api",
            "down hub/db",
        ]
    );
}

#[test]
fn down_with_a_target_stops_that_stack_and_leaves_what_it_requires() {
    let mut world = stack::world(1, &[ROOT]);
    let graph = stack::load(&mut world, ROOT);
    let fake = FakeDriver::default();
    world
        .run(async |sys| {
            let stacks = Stacks::new(sys, &graph, &fake)?;
            stacks
                .down(Some("hub/api"), Volumes::Keep, DryRun::Off)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(fake.calls(), ["down hub/api"]);
}
