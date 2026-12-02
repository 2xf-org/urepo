//! Table 9's release row: the guarantees of Table 4, with the process killed
//! at every step of the reconciler.
//!
//! The world is the TLA+ model's configuration: three projects, two
//! environments, two instances each. People push, pass checks, request,
//! approve, retarget and merge between runs; the reconciler's jobs run
//! together, each in its concurrency group, and are killed at seed-chosen
//! steps. `a` and `c` are bound by the contract `api`, whose file some
//! commits change and whose check some records declare compatible. The fakes
//! and the `deploy` command check *independence*, *only tested commits*,
//! *named approvers*, *no overlap* (every project's group, joint releases
//! included), *no replay* and *bracket* as they happen, and *agreement* in
//! the model's weakened form after every run; at the end, with no more
//! faults, every release whose gates pass must be live.

use std::sync::OnceLock;
use std::time::Duration;

use urepo_core::graph::Graph;
use urepo_core::model::{Commit, DryRun, ReleaseAddress};
use urepo_core::{ExitStatus, Exits};
use urepo_sys::Timestamp;
use urepo_sys::sim::{self, Chance, Faults, Kill, Outcome, World};

use crate::support::release::{self, Lab, Ledger};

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
/// Who approves: `alice` and `bob` count, `agent` and the app never do.
const PEOPLE: [&str; 5] = ["alice", "bob", "agent", release::APP, "alice"];

/// One thing a person or continuous integration does between runs.
fn act(lab: &Lab, world: &mut World) {
    let choice = lab.ledger().next() % 15;
    match choice {
        0 => {
            let mask = lab.ledger().next() % 7 + 1;
            let touched: Vec<&str> = PROJECTS
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, name)| *name)
                .collect();
            lab.ledger().push(&touched);
        }
        2 => {
            let mut ledger = lab.ledger();
            let project = PROJECTS[(ledger.next() % 3) as usize];
            let back = (ledger.next() % 3) as usize;
            let index = ledger.main.len().saturating_sub(1 + back);
            let target = ledger.main[index].id.clone();
            ledger.pass(project, &target);
        }
        1 | 3 | 4 => request(lab, world),
        5 | 6 => {
            let mut ledger = lab.ledger();
            if let Some(number) = open_pull(&mut ledger) {
                let person = PEOPLE[(ledger.next() % 5) as usize];
                ledger.approve(number, person);
            }
        }
        7 | 8 | 11 => {
            let mut ledger = lab.ledger();
            if let Some(number) = open_pull(&mut ledger) {
                if ledger.next().is_multiple_of(4) {
                    let person = PEOPLE[(ledger.next() % 3) as usize];
                    let target = ledger.head();
                    ledger.edit(number, person, &target);
                } else {
                    ledger.merge(number);
                }
            }
        }
        9 | 10 => {
            let minutes = lab.ledger().next() % 360 + 10;
            world.advance(Duration::from_secs(minutes * 60));
        }
        13 => {
            let mut ledger = lab.ledger();
            let mask = ledger.next() % 4;
            let touched: Vec<&str> = ["a", "c"]
                .iter()
                .enumerate()
                .filter(|(index, _)| mask & (1 << index) != 0)
                .map(|(_, name)| *name)
                .collect();
            ledger.push_contract(&touched);
        }
        14 => {
            let mut ledger = lab.ledger();
            let head = ledger.head();
            let environment = if ledger.next().is_multiple_of(2) {
                "staging"
            } else {
                "prod"
            };
            if let Some((peer, _)) = ledger.live(&format!("{environment}:c:east")) {
                ledger
                    .compatible
                    .insert(("a:compat".to_owned(), head, peer));
            }
        }
        _ => lab.ledger().pass_all(),
    }
}

/// A pull request not merged yet, most often the newest.
fn open_pull(ledger: &mut Ledger) -> Option<u64> {
    let open: Vec<u64> = ledger
        .pulls
        .iter()
        .filter(|pull| pull.merged.is_none())
        .map(|pull| pull.request.number)
        .collect();
    let newest = *open.last()?;
    if ledger.next().is_multiple_of(3) {
        Some(open[(ledger.next() % open.len() as u64) as usize])
    } else {
        Some(newest)
    }
}

/// Requests a release to `prod` of the commit live on both instances in
/// `staging`, or of the head, which may be untested, sometimes waiving a
/// gate.
fn request(lab: &Lab, world: &mut World) {
    let (project, target, waived, person) = {
        let mut ledger = lab.ledger();
        let project = PROJECTS[(ledger.next() % 3) as usize];
        let waived: &[&str] = match ledger.next() % 6 {
            0 => &["after"],
            1 => &["window"],
            _ => &[],
        };
        let east = ledger.live(&format!("staging:{project}:east"));
        let west = ledger.live(&format!("staging:{project}:west"));
        let target = match (east, west) {
            (Some((east, _)), Some((west, _)))
                if east == west && waived.is_empty() && !ledger.next().is_multiple_of(4) =>
            {
                east
            }
            _ => ledger.head(),
        };
        let person = PEOPLE[(ledger.next() % 3) as usize];
        (project, target, waived, person)
    };
    if let Outcome::Finished(result) = lab.request(world, project, &target, waived, person) {
        result.expect("a request of a commit of main is accepted");
    }
}

/// The release jobs of one schedule: `urepo ci apply --list`, then a person
/// acts, then one job per pending release, sometimes two for one group.
fn schedule(lab: &Lab, world: &mut World) {
    let listed = match lab.list(world) {
        Outcome::Finished(listed) => listed.expect("the list reads the records"),
        Outcome::Killed => return,
    };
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
            view.expect("a job reports its release");
        }
    }
}

fn assert_guarantees(lab: &Lab) {
    let mut ledger = lab.ledger();
    ledger.check_agreement();
    assert!(
        ledger.violations.is_empty(),
        "the release guarantees broke:\n{}",
        ledger.violations.join("\n")
    );
}

/// The next time `prod`'s window is open, a day after `wall`.
fn next_window(wall: Timestamp) -> Timestamp {
    let day = wall.unix_seconds() / 86_400 + 1;
    Timestamp::from_unix(Duration::from_secs(day * 86_400 + 7 * 3600))
}

/// With no more faults, every release whose gates pass becomes live.
fn assert_progress(lab: &Lab, world: &mut World) {
    world.set_faults(Faults::NONE);
    {
        let mut ledger = lab.ledger();
        ledger.failure_one_in = 0;
        let commits: Vec<Commit> = ledger.main.iter().map(|entry| entry.id.clone()).collect();
        for commit in &commits {
            for project in PROJECTS {
                ledger.pass(project, commit);
            }
        }
    }
    let wall = lab.ledger().wall;
    world.set_wall(next_window(wall));
    for _ in 0..3 {
        schedule_quietly(lab, world);
        world.advance(Duration::from_secs(61 * 60));
    }
    assert_guarantees(lab);
    let projects: Vec<_> = lab.graph.projects().collect();
    let status = lab.call(world, async |session, capabilities| {
        urepo_core::release::status(session, capabilities, &projects).await
    });
    for row in status.expect("the status reads").rows {
        if row.held_by.is_none() {
            assert_eq!(
                row.live, row.desired,
                "{}@{} {:?} passes its gates and is not live",
                row.project, row.environment, row.instance
            );
        }
    }
}

/// A schedule with nobody acting in between.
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
    world.set_wall(release::inside_window());
    for view in lab
        .round(world, &["a@staging".parse().expect("an address")])
        .finished()
        .expect("no faults")
    {
        view.expect("staging applies");
    }
    world.advance(Duration::from_secs(3600));
    lab.request(world, "a", &change, &[], "felipe")
        .finished()
        .expect("no faults")
        .expect("the request opens a pull request");
    let number = lab.ledger().pulls.len() as u64;
    lab.ledger().approve(number, "alice");
    lab.ledger().merge(number);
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
    assert!(end > start + 20, "the release takes {} steps", end - start);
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
        let ledger = lab.ledger();
        for instance in ["east", "west"] {
            let live = ledger
                .live(&format!("prod:a:{instance}"))
                .map(|(commit, _)| commit);
            assert_eq!(live.as_ref(), Some(&target), "killed at step {step}");
        }
    }
}
