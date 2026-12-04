//! The release invariants with the process killed at every step of the
//! reconciler.
//!
//! The world has three projects, `b` depending on `a`, in an automatic
//! `staging` and a requested `prod`. People push, pass checks and request,
//! sometimes an untested commit, sometimes waiving *after*, and sometimes the
//! same commit again, sometimes without a commit, for one project or for all;
//! someone dispatches runs the core must not count. The
//! reconciler's jobs run together, each in its concurrency group, with the
//! GitHub token set, and are killed at seed-chosen steps. The `deploy`
//! command, `prepare` and the fake GitHub check *no overlap*, *only tested
//! commits*, *only desired commits*, *no replay*, *no retry* of a failed
//! attempt, *after*, *no token* and *independence* as they happen. The job of
//! a request fails exactly when something holds a release the request names,
//! and lists the same releases as any other job. At the
//! end, with no more faults and every failed attempt asked for again, every
//! release whose gates pass must be live.

use std::sync::OnceLock;
use std::time::Duration;

use urepo_core::graph::Graph;
use urepo_core::model::{Commit, DryRun, EnvironmentName, ProjectName, ReleaseAddress};
use urepo_core::release::{CiApplyListView, Hold, ReleaseError, Scope};
use urepo_core::{Error, ExitStatus, Exits};
use urepo_sys::sim::{self, Chance, Faults, Kill, Outcome, World};

use crate::support::release::{self, Lab};

/// The standard world's graph, loaded once for every seed.
fn graph() -> Graph {
    static GRAPH: OnceLock<Graph> = OnceLock::new();
    GRAPH
        .get_or_init(|| release::load_graph(&release::standard_files()))
        .clone()
}

fn lab(world: &World) -> Lab {
    Lab::standard_with(graph(), world.seed())
}

const PROJECTS: [&str; 3] = ["a", "b", "c"];
const PEOPLE: [&str; 3] = ["mara", "felipe", "agent"];
/// What a request made on the Actions page can name in `prod`.
const SCOPES: [&str; 4] = ["all@prod", "a@prod", "b@prod", "c@prod"];

/// One thing a person or continuous integration does between runs.
fn act(lab: &Lab, world: &mut World) {
    let choice = lab.ledger().next() % 13;
    match choice {
        0 | 1 => {
            let mut ledger = lab.ledger();
            let mask = ledger.next() % 7 + 1;
            let touched: Vec<&str> = PROJECTS
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, name)| *name)
                .collect();
            ledger.push(&touched);
        }
        2 => {
            let mut ledger = lab.ledger();
            let project = PROJECTS[(ledger.next() % 3) as usize];
            let back = (ledger.next() % 3) as usize;
            let index = ledger.main.len().saturating_sub(1 + back);
            let target = ledger.main[index].id.clone();
            ledger.pass(project, &target);
        }
        3..=5 => request(lab, world),
        6 | 7 => {
            let mut ledger = lab.ledger();
            let project = PROJECTS[(ledger.next() % 3) as usize];
            request_again(&mut ledger, project);
        }
        8 => forge(lab),
        12 => {
            let mut ledger = lab.ledger();
            let scope = SCOPES[(ledger.next() % 4) as usize];
            let person = PEOPLE[(ledger.next() % 3) as usize];
            ledger.requested_default(scope, person);
        }
        9 => {
            let minutes = lab.ledger().next() % 360 + 10;
            world.advance(Duration::from_secs(minutes * 60));
        }
        _ => lab.ledger().pass_all(),
    }
}

/// Dispatches the newest request for `project@prod` again, as the Actions
/// tab would, when there is one.
fn request_again(ledger: &mut release::Ledger, project: &str) {
    let Some((run, inputs)) = ledger.newest_request(project, "prod") else {
        return;
    };
    let (name, actor) = (release::run_name(&inputs), run.actor.clone());
    ledger.start_run(name, &actor, "main");
}

/// Someone dispatches a run that is no request: on another branch, started
/// by another event, or waiving `checks`.
fn forge(lab: &Lab) {
    let mut ledger = lab.ledger();
    let project = PROJECTS[(ledger.next() % 3) as usize];
    let head = ledger.head();
    let name = release::run_name(&release::inputs(project, "prod", Some(&head), None));
    match ledger.next() % 3 {
        0 => {
            ledger.start_run(name, "agent", "feature");
        }
        1 => {
            let run = ledger.start_run(name, "agent", "main");
            let index = usize::try_from(run - 1).expect("a small run");
            ledger.runs[index].event = "push".to_owned();
        }
        _ => {
            ledger.start_run(
                format!("{name} override checks because late"),
                "agent",
                "main",
            );
        }
    }
}

/// Requests a release to `prod` of the commit live in `staging`, or of the
/// head, which may be untested, sometimes waiving *after*.
fn request(lab: &Lab, world: &mut World) {
    let (project, target, reason, person) = {
        let mut ledger = lab.ledger();
        let project = PROJECTS[(ledger.next() % 3) as usize];
        let reason = ledger.next().is_multiple_of(5).then_some("staging is down");
        let target = (!ledger.next().is_multiple_of(3)).then(|| ledger.head());
        let person = PEOPLE[(ledger.next() % 3) as usize];
        (project, target, reason, person)
    };
    match lab.request(world, project, target.as_ref(), reason, person) {
        Outcome::Finished(Ok(_)) => {}
        Outcome::Finished(Err(Error::Release(ReleaseError::NoTarget { .. }))) => {}
        Outcome::Finished(Err(error)) => panic!("a request of a commit of main fails: {error}"),
        Outcome::Killed => {}
    }
}

/// The release jobs of one run of the release workflow:
/// `urepo ci apply --list`, then a person acts, then one job per listed
/// release, sometimes two for one group.
fn schedule(lab: &Lab, world: &mut World) {
    let listed = match lab.list(world) {
        Outcome::Finished(listed) => listed.expect("the list reads GitHub"),
        Outcome::Killed => return,
    };
    let scope = SCOPES[(lab.ledger().next() % 4) as usize];
    if let Outcome::Finished(requested) = lab.list_for(world, scope) {
        assert_request_job(&requested.expect("the list reads GitHub"), &listed, scope);
    }
    act(lab, world);
    let mut addresses: Vec<ReleaseAddress> = listed
        .releases
        .iter()
        .map(|release| release.id.parse().expect("an id is a release address"))
        .collect();
    if let Some(first) = addresses.first().cloned()
        && lab.ledger().next().is_multiple_of(3)
    {
        addresses.push(first);
    }
    if let Outcome::Finished(views) = lab.round(world, &addresses) {
        for view in views {
            let view = view.expect("a job reports its release");
            assert_ne!(
                view.exit_status(),
                ExitStatus::Held,
                "a held release is no failed job"
            );
        }
    }
}

/// The job of the request for `scope` lists what any job lists, and fails
/// exactly when something holds a release of the scope, or one project's
/// request desires nothing.
fn assert_request_job(requested: &CiApplyListView, listed: &CiApplyListView, scope: &str) {
    let scope = Scope::parse(scope).expect("a scope");
    assert_eq!(requested.releases, listed.releases);
    assert_eq!(requested.held, listed.held);
    let covered = |project: &ProjectName, environment: &EnvironmentName| {
        scope.covers(&ReleaseAddress {
            project: project.clone(),
            environment: environment.clone(),
        })
    };
    let held = requested
        .held
        .iter()
        .filter(|held| covered(&held.project, &held.environment))
        .count();
    let nothing = requested
        .status
        .iter()
        .filter(|row| {
            scope.project.is_some()
                && covered(&row.project, &row.environment)
                && row.desired.is_none()
        })
        .count();
    assert_eq!(requested.refused.len(), held + nothing, "{requested:?}");
    let fails = requested.exit_status() == ExitStatus::Held;
    assert_eq!(fails, held + nothing > 0);
    for release in &requested.releases {
        assert!(
            !requested
                .refused
                .iter()
                .any(|refusal| refusal.starts_with(&format!("{}: ", release.id))),
            "{} is listed and refused",
            release.id
        );
    }
}

fn assert_guarantees(lab: &Lab) {
    let ledger = lab.ledger();
    assert!(
        ledger.violations.is_empty(),
        "the release guarantees broke:\n{}",
        ledger.violations.join("\n")
    );
}

/// With no more faults, a newer commit of every project, and every request
/// asked for again, every release that desires a commit and whose gates pass
/// becomes live.
fn assert_progress(lab: &Lab, world: &mut World) {
    world.set_faults(Faults::NONE);
    {
        let mut ledger = lab.ledger();
        ledger.failure_one_in = 0;
        ledger.push(&PROJECTS);
        let commits: Vec<Commit> = ledger.main.iter().map(|entry| entry.id.clone()).collect();
        for commit in &commits {
            for project in PROJECTS {
                ledger.pass(project, commit);
            }
        }
        for project in PROJECTS {
            request_again(&mut ledger, project);
        }
    }
    for _ in 0..3 {
        schedule_quietly(lab, world);
    }
    assert_guarantees(lab);
    let projects: Vec<_> = lab.graph.projects().collect();
    let status = lab.call(world, async |session, capabilities| {
        urepo_core::release::status(session, capabilities, &projects).await
    });
    for row in status.expect("the status reads").rows {
        assert!(
            !matches!(row.held_by, Some(Hold::FailedAttempt(_))),
            "{}@{} is held by an attempt asked for again",
            row.project,
            row.environment
        );
        if row.held_by.is_none() && row.desired.is_some() {
            assert_eq!(
                row.live, row.desired,
                "{}@{} passes its gates and is not live",
                row.project, row.environment
            );
        }
    }
}

/// A run of the release workflow with nobody acting in between.
fn schedule_quietly(lab: &Lab, world: &mut World) {
    let listed = lab
        .list(world)
        .finished()
        .expect("no faults")
        .expect("the list reads");
    let addresses: Vec<ReleaseAddress> = listed
        .releases
        .iter()
        .map(|release| release.id.parse().expect("an address"))
        .collect();
    for view in lab.round(world, &addresses).finished().expect("no faults") {
        view.expect("a job reports its release");
    }
}

fn scenario(world: &mut World) {
    let lab = lab(world);
    lab.install(world);
    world.set_variable("GITHUB_TOKEN", "ghs_release_job");
    world.set_variable("GH_TOKEN", "ghs_release_job");
    {
        let mut ledger = lab.ledger();
        ledger.oracle = true;
        ledger.failure_one_in = 7;
        ledger.pass_all();
    }
    world.set_faults(Faults {
        kill: Kill::Chance(Chance::one_in(150)),
        ..Faults::NONE
    });
    for _ in 0..12 {
        act(&lab, world);
        schedule(&lab, world);
        assert_guarantees(&lab);
    }
    assert_progress(&lab, world);
}

#[test]
fn the_release_guarantees_hold_under_kills_and_concurrent_jobs() {
    sim::check(scenario);
}

/// Sets up one release of `a` to `prod` that passes every gate, and returns
/// its target.
fn ready_release(world: &mut World) -> (Lab, Commit) {
    let lab = lab(world);
    lab.install(world);
    lab.ledger().oracle = true;
    let change = lab.ledger().push(&["a"]);
    lab.ledger().pass_all();
    for view in lab
        .round(world, &["a@staging".parse().expect("an address")])
        .finished()
        .expect("no faults")
    {
        view.expect("staging applies");
    }
    lab.request(world, "a", None, None, "felipe")
        .finished()
        .expect("no faults")
        .expect("the request is dispatched");
    (lab, change)
}

#[test]
fn a_kill_at_any_step_of_a_release_is_finished_by_the_next_run() {
    let mut reference = World::new(11);
    let (lab, _) = ready_release(&mut reference);
    let start = reference.trace().len() as u64;
    let view = lab
        .apply(&mut reference, "a@prod", DryRun::Off)
        .finished()
        .expect("no faults")
        .expect("the release applies");
    assert_eq!(view.exit_status(), ExitStatus::Success);
    let end = reference.trace().len() as u64;
    assert!(end > start + 8, "the release takes {} steps", end - start);
    for step in start..end {
        let mut world = World::new(11);
        let (lab, target) = ready_release(&mut world);
        world.set_faults(Faults {
            kill: Kill::AtStep(step),
            ..Faults::NONE
        });
        let first = lab.apply(&mut world, "a@prod", DryRun::Off);
        assert!(
            matches!(first, Outcome::Killed),
            "step {step} is inside the release"
        );
        world.set_faults(Faults::NONE);
        lab.apply(&mut world, "a@prod", DryRun::Off)
            .finished()
            .expect("no faults")
            .expect("the next run finishes the release");
        assert_guarantees(&lab);
        assert_eq!(
            lab.ledger().live("a", "prod").as_ref(),
            Some(&target),
            "killed at step {step}"
        );
    }
}
