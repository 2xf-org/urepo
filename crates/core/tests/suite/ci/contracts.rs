//! A contract's `check` run against each peer commit on the main branch
//! (§8.9): planned when the peer is live on another contract hash, recorded
//! under `trusted` with the peer commit in its key, and found by
//! `TrustedRecords::compatible` for that pair alone.

use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_core::ci::TrustedRecords;
use urepo_core::model::{Commit, TaskAddress};
use urepo_core::release::{Capabilities, DeploymentId, DeploymentRecord, DeploymentState, Trusted};
use urepo_core::{ExitStatus, Fault};
use urepo_sys::Timestamp;
use urepo_sys::sim::World;

use crate::support::release::{FakeGitHub, FakeHistory, Ledger, Shared};
use crate::support::session;
use crate::support::store;
use crate::support::workflow::{self, Branch, Commits, HEAD};
use crate::support::world::{self, ROOT};

/// The commit Portal is live on, whose schema is the first.
const LIVE: &str = "a1a1a1a1";

/// The root file with a contract between Hub and Portal, checked by
/// `hub:compat`.
const ROOT_FILE: &str = r#"[workspace]
name    = "cloud"
urepo = "0.1.0"

[store]
remote = "s3://bucket"

[environment.prod]
source = "main"

[contract.hub-portal]
paths = ["api/schema.json"]
binds = ["hub", "portal"]
check = "hub:compat"
"#;

/// Hub with its `compat` task, which reads the peer commit.
fn hub(pass: &str) -> String {
    format!(
        r#"[project]
name    = "hub"
depends = ["core"]

[task.build]
run     = "fake hub-build in=main.txt out=out/hub.txt"
inputs  = ["."]
outputs = ["out/hub.txt"]

[task.compat]
run  = "fake compat"
pass = [{pass}]

[release.prod]
apply = "deploy hub {{commit}}"
"#
    )
}

/// The workspace with the contract, `schema` as the contract's file, and
/// `pass` as the `pass` list of the check.
fn files(schema: &str, pass: &str) -> Vec<(String, String)> {
    let hub = hub(pass);
    workflow::tree(&[
        (".urepo/urepo.toml", ROOT_FILE),
        ("apps/hub/urepo.toml", &hub),
        ("api/schema.json", schema),
    ])
}

/// A main-branch machine at `HEAD` with `schema`, whose trees are `HEAD`'s
/// and `LIVE`'s.
fn main_machine(seed: u64, schema: &str, branch: Branch) -> World {
    let head = files(schema, r#""UREPO_PEER_COMMIT""#);
    let mut commits = Commits::new();
    commits.insert(HEAD.to_owned(), head.clone());
    commits.insert(LIVE.to_owned(), files("v1\n", r#""UREPO_PEER_COMMIT""#));
    let mut world = workflow::machine_with(seed, branch, commits);
    for (path, text) in &head {
        world
            .files_mut()
            .write(Path::new(ROOT).join(path), text.as_str());
    }
    world
}

/// GitHub with Portal live on `LIVE` in `prod`, and the history of `LIVE`
/// and then `HEAD` with `schema`.
fn outside(schema: &str) -> Shared {
    let trees = [
        (commit(LIVE), files("v1\n", r#""UREPO_PEER_COMMIT""#)),
        (commit(HEAD), files(schema, r#""UREPO_PEER_COMMIT""#)),
    ];
    let mut ledger = Ledger::of_trees(&trees);
    ledger.records.push(DeploymentRecord {
        id: DeploymentId(1),
        environment: "prod:portal".to_owned(),
        commit: commit(LIVE),
        state: DeploymentState::Success,
        updated: Timestamp::from_unix(Duration::from_secs(1)),
    });
    Arc::new(Mutex::new(ledger))
}

fn commit(text: &str) -> Commit {
    text.parse().expect("a commit")
}

/// `urepo ci jobs` with the release capabilities, returning the identifiers of
/// the jobs and how many times GitHub was read.
fn plan(world: &mut World, schema: &str) -> (Vec<String>, usize) {
    let shared = outside(schema);
    let github = FakeGitHub::over(&shared);
    let history = FakeHistory::over(&shared);
    let outcome = world.run(async |sys| {
        let session = session::empty(sys);
        let trusted = TrustedRecords::new(&session).expect("the workspace loads");
        let releases = Capabilities {
            github: &github,
            history: &history,
            trusted: &trusted,
        };
        workflow::jobs_with(sys, releases).await
    });
    let view = world::finished(outcome);
    let ids = view.jobs.iter().map(|job| job.id.clone()).collect();
    let calls = shared.lock().expect("no fake panicked").github_calls;
    (ids, calls)
}

fn check_jobs(ids: &[String]) -> Vec<&str> {
    ids.iter()
        .map(String::as_str)
        .filter(|id| id.starts_with("hub:compat+"))
        .collect()
}

/// Whether `hub:compat` declared `HEAD` compatible with `peer`.
fn compatible(world: &mut World, peer: &str) -> bool {
    let task: TaskAddress = "hub:compat".parse().expect("an address");
    let outcome = world.run(async |sys| {
        let session = session::empty(sys);
        let records = TrustedRecords::new(&session).expect("the workspace loads");
        let head: Commit = HEAD.parse().expect("a commit");
        let peer: Commit = peer.parse().expect("a commit");
        records.compatible(sys, &task, &head, &peer).await
    });
    outcome
        .finished()
        .expect("not killed")
        .expect("the records can be read")
}

#[test]
fn a_contract_change_plans_the_check_and_its_record_answers_for_that_peer_only() {
    let mut world = main_machine(1, "v2\n", Branch::Main);
    let (ids, _) = plan(&mut world, "v2\n");
    let id = format!("hub:compat+ubuntu-latest+{LIVE}");
    assert_eq!(check_jobs(&ids), [id.as_str()]);
    let view = world::finished(world.run(async |sys| workflow::run(sys, &id).await));
    assert_eq!(view.run.tasks.len(), 1);
    assert!(
        store::bucket_of(&mut world)
            .keys()
            .any(|key| key.starts_with("trusted/v1/records/"))
    );
    assert!(compatible(&mut world, LIVE));
    assert!(!compatible(&mut world, "d0d0d0d0"));
    let (again, _) = plan(&mut world, "v2\n");
    assert!(check_jobs(&again).is_empty(), "the check is now current");
}

#[test]
fn no_contract_change_plans_no_check() {
    let mut world = main_machine(2, "v1\n", Branch::Main);
    let (ids, reads) = plan(&mut world, "v1\n");
    assert!(check_jobs(&ids).is_empty());
    assert!(reads > 0, "the main branch reads what is live");
}

#[test]
fn a_pull_request_plans_no_check_and_reads_nothing_of_github() {
    let mut world = main_machine(3, "v2\n", Branch::PullRequest);
    let (ids, reads) = plan(&mut world, "v2\n");
    assert!(check_jobs(&ids).is_empty());
    assert_eq!(reads, 0);
}

#[test]
fn a_check_that_does_not_pass_the_peer_commit_is_a_configuration_error() {
    let mut world = workflow::machine(4, Branch::Main);
    for (path, text) in files("v1\n", "") {
        world.files_mut().write(Path::new(ROOT).join(path), text);
    }
    let error = world
        .run(async |sys| workflow::jobs(sys).await)
        .finished()
        .expect("not killed")
        .expect_err("the check is refused");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    let text = error.to_string();
    assert!(
        text.contains("hub-portal") && text.contains("hub:compat"),
        "{text}"
    );
}
