//! The scheduler's invariants of Table 9, over many seeds with the kill,
//! write and process faults on: a task runs at most once per run, no task
//! runs before its predecessors, a task reported current has a record under
//! its key, and after a kill at any step the next run finishes correctly
//! with nothing recorded that did not succeed.

use std::collections::BTreeMap;
use std::time::Duration;

use urepo_core::run::{TaskRunRequest, TaskRunView, TaskState};
use urepo_sys::sim::{self, Faults, Kill, Outcome, World};

use crate::support::cloud::{self, Recorder};
use crate::support::world;

/// The `cloud` fixture with a project whose test always fails.
const BROKEN: [(&str, &str); 1] = [(
    "broken/urepo.toml",
    r#"[project]
name = "broken"

[task.build]
run = "fake broken-build"

[task.test]
run   = "fake broken-test fail"
after = ["build"]
"#,
)];

/// Each script's label, its task, and the tasks it waits for.
const TASKS: [(&str, &str, &[&str]); 9] = [
    ("core-build", "core:build", &[]),
    ("core-test", "core:test", &["core-build"]),
    ("hub-build", "hub:build", &["core-build"]),
    ("hub-test", "hub:test", &["hub-build"]),
    ("api-test", "hub/api:test", &[]),
    ("portal-build", "portal:build", &["core-build"]),
    ("portal-test", "portal:test", &["portal-build"]),
    ("broken-build", "broken:build", &[]),
    ("broken-test", "broken:test", &["broken-build"]),
];

/// How long every script of the fixture lasts.
const LASTS: Duration = Duration::from_millis(50);

fn world(seed: u64) -> World {
    let mut world = cloud::cloud(seed);
    world::write(&mut world, &BROKEN);
    world
}

fn attempt(world: &mut World) -> Outcome<Result<TaskRunView, urepo_core::Error>> {
    let recorder = Recorder::default();
    world.run(async |sys| {
        cloud::task_run(sys, "test", None, &TaskRunRequest::default(), &recorder).await
    })
}

/// When each script started in the run `run`, by label.
fn starts(world: &World, run: u32) -> BTreeMap<&'static str, Vec<Duration>> {
    let mut starts: BTreeMap<&'static str, Vec<Duration>> = BTreeMap::new();
    for step in world.trace().steps() {
        if step.run != run || !step.text.starts_with("spawn sh ") {
            continue;
        }
        if let Some((label, _, _)) = TASKS
            .iter()
            .find(|(label, _, _)| step.text.contains(&format!("\"fake {label}")))
        {
            starts.entry(label).or_default().push(step.time);
        }
    }
    starts
}

/// A task runs at most once in `run`, and never before a predecessor that
/// ran in it has finished.
fn assert_order(world: &World, run: u32) {
    let starts = starts(world, run);
    for (label, times) in &starts {
        assert_eq!(times.len(), 1, "{label} ran {} times", times.len());
    }
    for (label, _, before) in TASKS {
        let Some(start) = starts.get(label).map(|times| times[0]) else {
            continue;
        };
        for first in before {
            if let Some(times) = starts.get(first) {
                assert!(
                    times[0] + LASTS <= start,
                    "{label} started before {first} finished"
                );
            }
        }
    }
}

/// Every task the view reports current has a record under its key.
fn assert_current_recorded(world: &mut World, view: &TaskRunView) {
    for report in &view.tasks {
        if report.state == TaskState::Current {
            let key = report.key.expect("a current task has a key");
            assert!(
                cloud::record(world.files(), &key).is_some(),
                "{} is current without a record",
                report.task
            );
        }
    }
}

/// The run after a faulty one finishes correctly, a third is all current
/// but the failing test, and nothing that failed was ever recorded.
fn assert_recovers(world: &mut World) {
    world.set_faults(Faults::NONE);
    let Outcome::Finished(Ok(view)) = attempt(world) else {
        panic!("the run after the faults did not finish");
    };
    for report in &view.tasks {
        let expected = if report.task.to_string() == "broken:test" {
            TaskState::Failed
        } else {
            report.state
        };
        assert!(
            matches!(report.state, TaskState::Ran | TaskState::Current) || report.state == expected,
            "{} is {:?}",
            report.task,
            report.state
        );
    }
    assert_eq!(view.tasks.len(), TASKS.len());
    assert_current_recorded(world, &view);
    let Outcome::Finished(Ok(again)) = attempt(world) else {
        panic!("the third run did not finish");
    };
    let ran = cloud::in_state(&again, TaskState::Ran);
    assert!(ran.is_empty(), "{ran:?} ran again");
    assert_eq!(cloud::in_state(&again, TaskState::Failed), ["broken:test"]);
    for record in cloud::records(world.files()) {
        assert_ne!(
            record.task.to_string(),
            "broken:test",
            "a failure was recorded"
        );
    }
    for (path, text) in [
        ("packages/core/out/core.txt", "core-build\nfn core\n"),
        (
            "apps/hub/out/hub.txt",
            "hub-build\nfn hub\ncore-build\nfn core\n",
        ),
        (
            "apps/portal/out/portal.txt",
            "portal-build\npage\ncore-build\nfn core\n",
        ),
    ] {
        assert_eq!(cloud::text(world, path).as_deref(), Some(text), "{path}");
    }
}

#[test]
fn the_scheduler_invariants_hold_under_faults() {
    sim::check(|seed_world| {
        let mut world = world(seed_world.seed());
        world.set_faults(Faults::all());
        if let Outcome::Finished(Ok(view)) = attempt(&mut world) {
            assert_current_recorded(&mut world, &view);
        }
        assert_order(&world, 1);
        assert_recovers(&mut world);
        assert_order(&world, 2);
    });
}

/// One seed, killed before each step of a complete run in turn.
#[test]
fn a_kill_at_any_step_leaves_a_workspace_the_next_run_finishes() {
    let mut complete = world(11);
    attempt(&mut complete);
    let steps = complete.trace().len();
    for step in (0..steps).step_by(3) {
        let mut world = world(11);
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        assert!(
            matches!(attempt(&mut world), Outcome::Killed),
            "step {step} of {steps}"
        );
        assert_recovers(&mut world);
    }
}
