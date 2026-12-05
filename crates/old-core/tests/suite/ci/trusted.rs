//! The trusted records of a commit: keys
//! computed in the commit's own tree and looked up under `trusted` only.

use std::path::Path;
use std::time::Duration;

use urepo_old_core::Error;
use urepo_old_core::ci::TrustedRecords;
use urepo_old_core::model::{Commit, ProjectName, TaskAddress};
use urepo_old_core::release::Trusted;
use urepo_sys::sim::{Bucket, Faults, Kill, Outcome, World};
use urepo_sys::{Sys, Timestamp};

use crate::support::session;
use crate::support::store::{self, BASE, Job};
use crate::support::workflow::{self, Commits};
use crate::support::world::ROOT;

/// Hub at the commit the main branch tested.
const TESTED: &str = "c0ffee01";

fn commit(text: &str) -> Commit {
    text.parse().expect("a commit")
}

fn project(text: &str) -> ProjectName {
    text.parse().expect("a project name")
}

/// The trees of the tested commit and of commits with one change each.
fn commits() -> Commits {
    let mut commits = Commits::new();
    commits.insert(TESTED.to_owned(), workflow::tree(&[]));
    commits.insert(
        "a11a11a1".to_owned(),
        workflow::tree(&[("apps/hub/api/handler.txt", "fn handler two\n")]),
    );
    commits.insert(
        "c04ec04e".to_owned(),
        workflow::tree(&[("packages/core/src.txt", "fn core two\n")]),
    );
    commits
}

/// A machine on `branch` whose every job ran on the workspace as it is at
/// the tested commit.
fn after_every_job(seed: u64, branch: Job) -> World {
    let mut world = workflow::machine_with(seed, branch, commits());
    workflow::run_every_job(&mut world);
    world
}

/// The tasks of `project` without a trusted record at `at`.
fn untested(world: &mut World, project_name: &str, at: &str) -> Vec<String> {
    let outcome = world.run(async |sys| {
        let session = session::empty(sys);
        let records = TrustedRecords::new(&session).expect("the workspace loads");
        records
            .untested(sys, &project(project_name), &commit(at))
            .await
    });
    match outcome {
        Outcome::Finished(Ok(tasks)) => tasks.iter().map(TaskAddress::to_string).collect(),
        Outcome::Finished(Err(error)) => panic!("the records cannot be read: {error}"),
        Outcome::Killed => panic!("the run was killed"),
    }
}

/// Whether `project` is tested at `at`, through the trait, or `None` when
/// the commit has no such project.
async fn answer(sys: &dyn Sys, project_name: &str, at: &str) -> Result<Option<bool>, Error> {
    let session = session::empty(sys);
    let records = TrustedRecords::new(&session)?;
    Ok(records
        .tested(sys, &project(project_name), &commit(at))
        .await?)
}

/// As [`answer`], for a run that is not killed and a project the commit has.
async fn tested(sys: &dyn Sys, project_name: &str, at: &str) -> bool {
    answer(sys, project_name, at)
        .await
        .expect("the records can be read")
        .expect("the commit has the project")
}

#[test]
fn a_commit_whose_tasks_all_have_trusted_records_is_tested() {
    let mut world = after_every_job(1, Job::Main);
    for name in ["core", "hub", "hub/api", "portal"] {
        assert_eq!(
            untested(&mut world, name, TESTED),
            Vec::<String>::new(),
            "{name}"
        );
    }
}

/// A project that the commit does not have is no error: the answer says so.
#[test]
fn a_project_the_commit_lacks_is_neither_tested_nor_untested() {
    let mut world = after_every_job(3, Job::Main);
    let answered = world
        .run(async |sys| answer(sys, "nothing", TESTED).await)
        .finished()
        .expect("not killed")
        .expect("the records can be read");
    assert_eq!(answered, None);
}

#[test]
fn one_missing_record_names_the_task() {
    let mut world = after_every_job(2, Job::Main);
    assert_eq!(
        untested(&mut world, "hub/api", "a11a11a1"),
        ["hub/api:test"]
    );
    assert_eq!(
        untested(&mut world, "hub", "a11a11a1"),
        Vec::<String>::new()
    );
}

/// *Only tested commits*: what a pull request's jobs ran, kept only in
/// the local store, is not a trusted record.
#[test]
fn a_record_a_pull_request_kept_locally_does_not_count() {
    let mut world = after_every_job(3, Job::PullRequest);
    assert_eq!(
        untested(&mut world, "core", TESTED),
        ["core:build", "core:test"]
    );
}

#[test]
fn an_untested_dependency_fails_the_project() {
    let mut world = after_every_job(4, Job::Main);
    assert_eq!(
        untested(&mut world, "core", "c04ec04e"),
        ["core:build", "core:test"]
    );
    assert_eq!(
        untested(&mut world, "hub", "c04ec04e"),
        ["hub:build", "hub:test"]
    );
    assert!(
        !world
            .run(async |sys| tested(sys, "hub", "c04ec04e").await)
            .finished()
            .expect("not killed")
    );
}

#[test]
fn a_commit_the_clone_lacks_is_an_error_that_says_to_fetch_the_history() {
    let mut world = after_every_job(6, Job::Main);
    let error = world
        .run(async |sys| {
            let session = session::empty(sys);
            let records = TrustedRecords::new(&session).expect("the workspace loads");
            records
                .tested(sys, &project("hub"), &commit("deadbeef"))
                .await
        })
        .finished()
        .expect("not killed")
        .expect_err("the commit is missing");
    assert!(error.to_string().contains("fetch-depth: 0"), "{error}");
}

/// A process killed at any step while it checks a commit leaves nothing
/// that changes the next answer, and the next run a day later removes what
/// the killed one left.
#[test]
fn a_kill_while_a_tree_exists_leaves_nothing_that_breaks_the_next_run() {
    let mut prepared = after_every_job(7, Job::Main);
    let objects: Vec<(String, Vec<u8>)> = {
        let bucket = store::bucket_of(&mut prepared);
        let keys: Vec<String> = bucket.keys().map(str::to_owned).collect();
        keys.into_iter()
            .map(|key| {
                let bytes = bucket.object(&key).expect("listed").to_vec();
                (key, bytes)
            })
            .collect()
    };
    let fresh = |seed: u64| {
        let mut world = workflow::machine_with(seed, Job::Main, commits());
        let bucket = world.service_mut::<Bucket>(BASE).expect("served");
        for (key, bytes) in &objects {
            bucket.put_object(key, bytes.clone(), Timestamp::from_unix(Duration::ZERO));
        }
        world
    };
    let mut complete = fresh(70);
    assert!(
        complete
            .run(async |sys| tested(sys, "hub", TESTED).await)
            .finished()
            .expect("not killed")
    );
    let steps = complete.trace().steps().len();
    let trees = Path::new(ROOT).join(".urepo/local/trees");
    for step in 0..steps {
        let mut world = fresh(70);
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        assert!(matches!(
            world.run(async |sys| answer(sys, "hub", TESTED).await),
            Outcome::Killed
        ));
        world.set_faults(Faults::NONE);
        world.advance(Duration::from_secs(2 * 24 * 60 * 60));
        assert!(
            world
                .run(async |sys| tested(sys, "hub", TESTED).await)
                .finished()
                .expect("not killed"),
            "after a kill at step {step}"
        );
        let left: Vec<String> = world
            .files()
            .paths()
            .filter(|path| path.starts_with(&trees) && *path != trees)
            .map(|path| path.display().to_string())
            .collect();
        assert!(left.is_empty(), "after a kill at step {step}: {left:?}");
    }
}

/// A commit from before the root file moved into `.urepo` is refused with
/// the error that says where the root file lives now: no release can have
/// tested it, so nothing reads its old layout.
#[test]
fn a_commit_with_the_root_file_in_the_old_place_is_refused() {
    let mut old = workflow::tree(&[]);
    let at = old
        .iter()
        .position(|(path, _)| path == ".urepo/urepo.toml")
        .expect("the tree has a root file");
    let (_, root) = old.remove(at);
    old.push(("urepo.toml".to_owned(), root));
    let mut commits = commits();
    commits.insert("01d01d01".to_owned(), old);
    let mut world = workflow::machine_with(9, Job::Main, commits);
    let error = world
        .run(async |sys| {
            let session = session::empty(sys);
            let records = TrustedRecords::new(&session).expect("the workspace loads");
            records
                .tested(sys, &project("hub"), &commit("01d01d01"))
                .await
        })
        .finished()
        .expect("not killed")
        .expect_err("the old layout is refused");
    let text = error.to_string();
    assert!(
        text.contains("the workspace at commit 01d01d01: "),
        "{text}"
    );
    assert!(
        text.contains("urepo.toml is in the old place of the root file"),
        "{text}"
    );
}
