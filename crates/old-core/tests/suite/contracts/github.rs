//! `golden/github.txt` and the views of releases and of the check workflow:
//! the release scenario of `release/acceptance.rs` against the faked
//! GitHub of `support/release.rs`, and a pull request's check run
//! against the bucket of `support/workflow.rs`.
//!
//! What GitHub holds afterwards is a contract with every repository's
//! history: the deployments that record releases, the release workflow's
//! dispatches and run names, and the `GITHUB_OUTPUT` and
//! `GITHUB_STEP_SUMMARY` lines.

use std::fmt::Write as _;

use urepo_old_core::model::{DryRun, ReleaseAddress};
use urepo_old_core::release::ReleaseOutcome;
use urepo_sys::sim::World;

use super::views;
use crate::support::golden;
use crate::support::release::Lab;
use crate::support::store::{self, Job};
use crate::support::workflow::{self, OUTPUT, SUMMARY};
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
        .request(&mut world, "a", "felipe")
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

    let list = lab.call(&mut world, async |session, capabilities| {
        urepo_old_core::release::list(session, capabilities.forge, &address("a@prod")).await
    });
    views::golden(
        "release-list",
        &list.expect("the scenario runs without faults"),
    );
    let projects: Vec<_> = lab.graph.projects().collect();
    let status = lab.call(&mut world, async |session, capabilities| {
        urepo_old_core::release::status(session, capabilities, &projects).await
    });
    views::golden(
        "release-status",
        &status.expect("the scenario runs without faults"),
    );

    let ledger = lab.ledger();
    assert!(ledger.violations.is_empty(), "{:?}", ledger.violations);
    let mut text =
        String::from("# deployments: id environment task commit state request created\n");
    for deployment in &ledger.deployments {
        let request = deployment
            .request
            .map_or_else(|| "none".to_owned(), |run| run.to_string());
        writeln!(
            text,
            "{} {} {} {} {} {request} {}",
            deployment.id,
            deployment.environment,
            deployment.task,
            deployment.commit,
            deployment.state,
            deployment.created
        )
        .expect("a string");
    }
    text.push_str("\n# requests made: branch and what was asked\n");
    for (branch, ask) in &ledger.dispatches {
        let ask = serde_json::to_string(ask).expect("what was asked is JSON");
        writeln!(text, "{branch} {ask}").expect("a string");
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
/// `urepo ci jobs` and `urepo ci run` of each job.
pub(crate) fn check_scenario() -> (World, String) {
    let mut main = workflow::machine(1, Job::Main);
    workflow::run_every_job(&mut main);
    let mut world = workflow::machine(2, Job::PullRequest);
    store::carry(&mut main, &mut world);
    world::write(&mut world, &[("apps/portal/page.txt", "page two\n")]);
    world.files_mut().write(OUTPUT, "earlier=1\n");
    let jobs = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    views::golden("ci-jobs", &jobs);
    let (runner, group) = (jobs.jobs[0].runner.clone(), jobs.jobs[0].group.clone());
    let ran = world::finished(world.run(async |sys| workflow::run(sys, &runner, &group).await));
    views::golden("ci-run", &ran);
    let mut read = |path: &str| {
        String::from_utf8(world.files().read(path).expect("written").to_vec()).expect("text")
    };
    let output = read(OUTPUT);
    let summary = read(SUMMARY);
    let text = format!(
        "# GITHUB_OUTPUT after `urepo ci jobs`\n{output}\n# GITHUB_STEP_SUMMARY after `urepo ci run {runner}`\n{summary}"
    );
    (world, text)
}

#[test]
fn what_a_release_and_a_check_leave_on_github() {
    let (_, release) = release_scenario();
    let (_, check) = check_scenario();
    golden::assert_golden("github.txt", &format!("{release}\n{check}"));
}
