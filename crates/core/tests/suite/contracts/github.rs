//! `golden/github.txt` and the views of releases and of the check workflow:
//! the release scenario of `release/acceptance.rs` against the faked
//! GitHub of `support/release.rs`, and a pull request's check run
//! against the bucket of `support/workflow.rs`.
//!
//! What GitHub holds afterwards is a contract with every repository's
//! history: deployment record names and states, the release pull request's
//! branch, title, body and file, the workflow's inputs, the comment, and
//! the `GITHUB_OUTPUT` lines.

use std::fmt::Write as _;
use std::time::Duration;

use urepo_core::model::{DryRun, ReleaseAddress};
use urepo_core::release::{ReleaseOutcome, Waiver};
use urepo_sys::sim::World;

use super::views;
use crate::support::golden;
use crate::support::release::{self, Lab};
use crate::support::store;
use crate::support::workflow::{self, Branch, FakeComments, OUTPUT};
use crate::support::world;

fn address(text: &str) -> ReleaseAddress {
    text.parse().expect("a release address")
}

/// The release scenario: `a` and `c` reach staging together (a contract
/// binds them), then `a` alone is requested, approved and released to prod.
/// Returns the world, so that its trace can be read.
pub(crate) fn release_scenario() -> (World, String) {
    let mut world = World::new(3);
    let lab = Lab::standard(3);
    lab.install(&mut world);
    lab.ledger().oracle = true;
    world.set_wall(release::inside_window());

    let change = lab.ledger().push(&["a", "c"]);
    lab.ledger().pass_all();
    let pending = lab
        .list(&mut world)
        .finished()
        .expect("the scenario runs without faults")
        .expect("the scenario runs without faults");
    views::golden("ci-apply-list", &pending);
    let plan = lab.call(&mut world, async |session, capabilities| {
        urepo_core::release::plan(session, capabilities, &address("a@staging"), None, None).await
    });
    views::golden(
        "release-plan",
        &plan.expect("the scenario runs without faults"),
    );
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

    world.advance(Duration::from_secs(3600));
    let waiver = Waiver {
        gates: Vec::new(),
        reason: None,
    };
    let requested = lab.call(&mut world, async |session, capabilities| {
        urepo_core::release::request(
            session,
            capabilities,
            &address("a@prod"),
            Some(&change),
            &waiver,
            DryRun::Off,
        )
        .await
    });
    views::golden(
        "release-request",
        &requested.expect("the scenario runs without faults"),
    );
    let pull = lab
        .request(&mut world, "a", &change, &[], "felipe")
        .finished()
        .expect("the scenario runs without faults")
        .expect("the scenario runs without faults");
    views::golden("ci-request", &pull);
    lab.ledger().approve(1, "alice");
    lab.ledger().merge(1);
    let prod = lab
        .apply(&mut world, "a@prod", DryRun::Off)
        .finished()
        .expect("the scenario runs without faults")
        .expect("the scenario runs without faults");
    assert_eq!(prod.release.outcome, ReleaseOutcome::Applied);

    let list = lab.call(&mut world, async |session, capabilities| {
        urepo_core::release::list(session, capabilities.github, &address("a@prod"), None).await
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
    lab.ledger().push_contract(&["a", "c"]);
    lab.ledger().pass_all();
    let joint = lab.call(&mut world, async |session, capabilities| {
        urepo_core::release::plan(session, capabilities, &address("a@staging"), None, None).await
    });
    views::golden(
        "release-plan-joint",
        &joint.expect("the scenario runs without faults"),
    );

    let ledger = lab.ledger();
    assert!(ledger.violations.is_empty(), "{:?}", ledger.violations);
    let mut text = String::from("# deployment records: id environment commit state updated\n");
    for record in &ledger.records {
        writeln!(
            text,
            "{} {} {} {} {}",
            record.id, record.environment, record.commit, record.state, record.updated
        )
        .expect("a string");
    }
    text.push_str("\n# workflow dispatches\n");
    for inputs in &ledger.dispatches {
        writeln!(text, "{}", serde_json::to_string(inputs).expect("JSON")).expect("a string");
    }
    text.push_str("\n# the release pull request as `urepo ci request` asked for it\n");
    writeln!(text, "branch  {}", pull.change.branch).expect("a string");
    writeln!(text, "base    {}", pull.change.base).expect("a string");
    writeln!(text, "title   {}", pull.change.title).expect("a string");
    writeln!(text, "path    {}", pull.change.path.display()).expect("a string");
    writeln!(
        text,
        "--- content\n{}--- body\n{}",
        pull.change.content, pull.change.body
    )
    .expect("a string");
    text.push_str("\n# pull requests as GitHub keeps them\n");
    for kept in &ledger.pulls {
        let approvals: Vec<String> = kept
            .request
            .approvals
            .iter()
            .map(|approval| format!("{}@{}", approval.reviewer, approval.commit))
            .collect();
        let merged = kept
            .merged
            .as_ref()
            .map_or_else(|| "open".to_owned(), ToString::to_string);
        writeln!(
            text,
            "#{} by {} head {} by {} approvals [{}] merged {} file {}",
            kept.request.number,
            kept.request.author,
            kept.request.head,
            kept.request.head_author,
            approvals.join(", "),
            merged,
            kept.path.display()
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
