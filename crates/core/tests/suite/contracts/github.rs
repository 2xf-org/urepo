//! `golden/github.txt` and the views of releases and of the check workflow:
//! the release scenario of `release/acceptance.rs` against the faked
//! GitHub of `support/release.rs`, and a pull request's check run
//! against the bucket of `support/workflow.rs`.
//!
//! What GitHub holds afterwards is a contract with every repository's
//! history: the deployments that record releases, the release workflow's
//! dispatches and run names, the comment, and the `GITHUB_OUTPUT` lines.

use std::fmt::Write as _;

use urepo_core::model::{DryRun, ReleaseAddress};
use urepo_core::release::ReleaseOutcome;
use urepo_sys::sim::World;

use super::views;
use crate::support::golden;
use crate::support::release::{Lab, RunState};
use crate::support::store;
use crate::support::workflow::{self, Branch, FakeComments, OUTPUT};
use crate::support::world;

fn address(text: &str) -> ReleaseAddress {
    text.parse().expect("a release address")
}

/// The release scenario: `a` and `c` reach staging together, then `a` alone
/// is requested and released to prod. Returns the world, so that its trace
/// can be read.
pub(crate) fn release_scenario() -> (World, String) {
    let mut world = World::new(3);
    let lab = Lab::standard(3);
    lab.install(&mut world);
    lab.ledger().oracle = true;

    let change = lab.ledger().push(&["a", "c"]);
    lab.ledger().pass_all();
    let pending = lab
        .list(&mut world)
        .finished()
        .expect("the scenario runs without faults")
        .expect("the scenario runs without faults");
    views::golden("ci-apply-list", &pending);
    let dry = lab
        .apply(&mut world, "a@staging", DryRun::On)
        .finished()
        .expect("the scenario runs without faults")
        .expect("the scenario runs without faults");
    views::golden("ci-apply-dry-run", &dry);
    let ids: Vec<ReleaseAddress> = pending
        .releases
        .iter()
        .map(|release| address(&release.id))
        .collect();
    let applied = lab
        .round(&mut world, &ids)
        .finished()
        .expect("the scenario runs without faults");
    let first = applied[0]
        .as_ref()
        .expect("the scenario runs without faults");
    assert_eq!(first.release.outcome, ReleaseOutcome::Applied);
    views::golden("ci-apply", first);

    let plan = lab.plan(&mut world, &address("a@prod"), None);
    views::golden(
        "release-plan",
        &plan.expect("the scenario runs without faults"),
    );
    let requested = lab
        .request(&mut world, "a", None, None, "felipe")
        .finished()
        .expect("the scenario runs without faults")
        .expect("the scenario runs without faults");
    views::golden("release-request", &requested);
    let prod = lab
        .apply(&mut world, "a@prod", DryRun::Off)
        .finished()
        .expect("the scenario runs without faults")
        .expect("the scenario runs without faults");
    assert_eq!(prod.release.outcome, ReleaseOutcome::Applied);
    assert_eq!(prod.release.desired.as_ref(), Some(&change));
    lab.ledger().end_runs(RunState::Succeeded);

    let list = lab.call(&mut world, async |session, capabilities| {
        urepo_core::release::list(session, capabilities.github, &address("a@prod")).await
    });
    views::golden(
        "release-list",
        &list.expect("the scenario runs without faults"),
    );
    let projects: Vec<_> = lab.graph.projects().collect();
    let status = lab.call(&mut world, async |session, capabilities| {
        urepo_core::release::status(session, capabilities, &projects).await
    });
    views::golden(
        "release-status",
        &status.expect("the scenario runs without faults"),
    );

    let ledger = lab.ledger();
    assert!(ledger.violations.is_empty(), "{:?}", ledger.violations);
    let mut text = String::from("# deployments: id environment task commit success created\n");
    for deployment in &ledger.deployments {
        writeln!(
            text,
            "{} {} {} {} {} {}",
            deployment.id,
            deployment.environment,
            deployment.task,
            deployment.commit,
            deployment.success,
            deployment.created
        )
        .expect("a string");
    }
    text.push_str("\n# workflow dispatches: branch inputs\n");
    for (branch, inputs) in &ledger.dispatches {
        writeln!(text, "{branch} {}", inputs.to_dispatch()).expect("a string");
    }
    text.push_str("\n# runs of the release workflow: id branch event actor name\n");
    for run in &ledger.runs {
        writeln!(
            text,
            "{} {} {} {} {}",
            run.id, run.branch, run.event, run.actor, run.name
        )
        .expect("a string");
    }
    text.push_str("\n# apply commands, in the order they started\n");
    for apply in &ledger.applies {
        writeln!(text, "{apply}").expect("a string");
    }
    drop(ledger);
    (world, text)
}

/// A pull request's check run after the main branch recorded the workspace:
/// `urepo ci jobs`, `urepo ci run` of each job and `urepo ci result`.
pub(crate) fn check_scenario() -> (World, String) {
    let mut main = workflow::machine(1, Branch::Main);
    workflow::run_every_job(&mut main);
    let mut world = workflow::machine(2, Branch::PullRequest);
    store::carry(&mut main, &mut world);
    world::write(&mut world, &[("apps/portal/page.txt", "page two\n")]);
    world.files_mut().write(OUTPUT, "earlier=1\n");
    let jobs = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    views::golden("ci-jobs", &jobs);
    let id = jobs.jobs[0].id.clone();
    let ran = world::finished(world.run(async |sys| workflow::run(sys, &id).await));
    views::golden("ci-run", &ran);
    let comments = FakeComments::default();
    let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    views::golden("ci-result", &result);
    let output = String::from_utf8(world.files().read(OUTPUT).expect("written").to_vec())
        .expect("the output is text");
    let mut text = format!("# GITHUB_OUTPUT after `urepo ci jobs`\n{output}");
    for kept in comments.kept() {
        writeln!(
            text,
            "\n# comment on pull request {} with marker {} (written {} times)\n{}",
            kept.pull_request, kept.marker, kept.writes, kept.body
        )
        .expect("a string");
    }
    (world, text)
}

#[test]
fn what_a_release_and_a_check_leave_on_github() {
    let (_, release) = release_scenario();
    let (_, check) = check_scenario();
    golden::assert_golden("github.txt", &format!("{release}\n{check}"));
}
