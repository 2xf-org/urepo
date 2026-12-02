//! The trusted records of a commit (§8.5, §8.6, §8.9, Table 4): keys
//! computed in the commit's own tree and looked up under `trusted` only.

use std::path::Path;
use std::time::Duration;

use urepo_core::Error;
use urepo_core::ci::TrustedRecords;
use urepo_core::model::{Commit, ProjectName, TaskAddress};
use urepo_core::release::{ReleaseError, Trusted};
use urepo_sys::sim::{Bucket, Faults, Kill, Outcome, World};
use urepo_sys::{Sys, Timestamp};

use crate::support::session;
use crate::support::store::{self, BASE};
use crate::support::workflow::{self, Branch, Commits};
use crate::support::world::{self, ROOT};

/// Hub at the commit the main branch tested.
const TESTED: &str = "c0ffee01";

/// The `web` project, whose image task writes its digest as the `docker`
/// extension does.
const WEB: [(&str, &str); 2] = [
    (
        "apps/web/urepo.toml",
        r#"[project]
name = "web"

[image.web]
dockerfile = "Dockerfile"

[task.image-web]
run     = "fake sha256:41d7 in=Dockerfile out=.urepo/local/image-web.digest"
inputs  = ["Dockerfile"]
outputs = [".urepo/local/image-web.digest"]
"#,
    ),
    ("apps/web/Dockerfile", "FROM base\n"),
];

fn commit(text: &str) -> Commit {
    text.parse().expect("a commit")
}

fn project(text: &str) -> ProjectName {
    text.parse().expect("a project name")
}

/// The trees of the tested commit, with `web` as the commit has it, and of
/// commits with one change each.
fn commits(web: &[(&str, &str)]) -> Commits {
    let tested: Vec<(&str, &str)> = web.to_vec();
    let mut commits = Commits::new();
    commits.insert(TESTED.to_owned(), workflow::tree(&tested));
    let mut api = tested.clone();
    api.push(("apps/hub/api/handler.txt", "fn handler two\n"));
    commits.insert("a11a11a1".to_owned(), workflow::tree(&api));
    let mut core = tested;
    core.push(("packages/core/src.txt", "fn core two\n"));
    commits.insert("c04ec04e".to_owned(), workflow::tree(&core));
    commits
}

/// A machine on `branch` whose every job ran on the workspace as it is at
/// the tested commit.
fn after_every_job(seed: u64, branch: Branch) -> World {
    after_every_job_with(seed, branch, &WEB)
}

/// As [`after_every_job`], with `web` for the `web` project.
fn after_every_job_with(seed: u64, branch: Branch, web: &[(&str, &str)]) -> World {
    let mut world = workflow::machine_with(seed, branch, commits(web));
    world::write(&mut world, web);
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

/// Whether `project` is tested at `at`, through the trait.
async fn answer(sys: &dyn Sys, project_name: &str, at: &str) -> Result<bool, Error> {
    let session = session::empty(sys);
    let records = TrustedRecords::new(&session)?;
    Ok(records
        .tested(sys, &project(project_name), &commit(at))
        .await?)
}

/// As [`answer`], for a run that is not killed.
async fn tested(sys: &dyn Sys, project_name: &str, at: &str) -> bool {
    answer(sys, project_name, at)
        .await
        .expect("the records can be read")
}

#[test]
fn a_commit_whose_tasks_all_have_trusted_records_is_tested() {
    let mut world = after_every_job(1, Branch::Main);
    for name in ["core", "hub", "hub/api", "portal", "web"] {
        assert_eq!(
            untested(&mut world, name, TESTED),
            Vec::<String>::new(),
            "{name}"
        );
    }
}

#[test]
fn one_missing_record_names_the_task() {
    let mut world = after_every_job(2, Branch::Main);
    assert_eq!(
        untested(&mut world, "hub/api", "a11a11a1"),
        ["hub/api:test"]
    );
    assert_eq!(
        untested(&mut world, "hub", "a11a11a1"),
        Vec::<String>::new()
    );
}

/// *Only tested commits*: what a pull request's jobs recorded, in their
/// prefix and in the local store, is not a trusted record.
#[test]
fn a_record_under_a_pull_request_or_in_the_local_store_does_not_count() {
    let mut world = after_every_job(3, Branch::PullRequest);
    assert_eq!(
        untested(&mut world, "core", TESTED),
        ["core:build", "core:test"]
    );
}

#[test]
fn an_untested_dependency_fails_the_project() {
    let mut world = after_every_job(4, Branch::Main);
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

/// `{image:NAME}`: the digest file of the image task's trusted record.
#[test]
fn the_digest_comes_back() {
    let mut world = after_every_job(5, Branch::Main);
    let digest = world.run(async |sys| {
        let session = session::empty(sys);
        let records = TrustedRecords::new(&session).expect("the workspace loads");
        records
            .image_digest(
                sys,
                &project("web"),
                &"web".parse().expect("an image name"),
                &commit(TESTED),
            )
            .await
    });
    assert_eq!(
        digest
            .finished()
            .expect("not killed")
            .expect("the records can be read"),
        Some("sha256:41d7".to_owned())
    );
}

/// The core never names the digest's file: an image task whose archive
/// holds another number of files than one cannot say which it is.
#[test]
fn an_image_archive_of_two_files_is_an_error_that_says_so() {
    let two = [
        (
            "apps/web/urepo.toml",
            r#"[project]
name = "web"

[image.web]
dockerfile = "Dockerfile"

[task.image-web]
run     = "fake sha256:41d7 in=Dockerfile out=dist/digest"
inputs  = ["Dockerfile"]
outputs = ["dist/digest", "Dockerfile"]
"#,
        ),
        ("apps/web/Dockerfile", "FROM base\n"),
    ];
    let mut world = after_every_job_with(7, Branch::Main, &two);
    let error = world
        .run(async |sys| {
            let session = session::empty(sys);
            let records = TrustedRecords::new(&session).expect("the workspace loads");
            records
                .image_digest(
                    sys,
                    &project("web"),
                    &"web".parse().expect("an image name"),
                    &commit(TESTED),
                )
                .await
        })
        .finished()
        .expect("not killed")
        .expect_err("two files are not one digest");
    assert!(
        error.to_string().contains("its archive holds 2 files"),
        "{error}"
    );
}

#[test]
fn a_commit_the_clone_lacks_is_an_error_that_says_to_fetch_the_history() {
    let mut world = after_every_job(6, Branch::Main);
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
    let mut prepared = after_every_job(7, Branch::Main);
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
        let mut world = workflow::machine_with(seed, Branch::Main, commits(&WEB));
        world::write(&mut world, &WEB);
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

/// §8.9: the contract's `check` task declared the change compatible only
/// with the peer commit its trusted record was computed for.
#[test]
fn a_check_recorded_for_one_peer_commit_is_compatible_with_that_peer_only() {
    let check = r#"[project]
name = "web"

[task.check]
run  = "fake check in=Dockerfile"
pass = ["UREPO_PEER_COMMIT"]
"#;
    let files = [
        ("apps/web/urepo.toml", check),
        ("apps/web/Dockerfile", "FROM base\n"),
    ];
    let mut commits = Commits::new();
    commits.insert(TESTED.to_owned(), workflow::tree(&files));
    let mut world = workflow::machine_with(8, Branch::Main, commits);
    world::write(&mut world, &files);
    world.set_variable("UREPO_PEER_COMMIT", "abcd1234");
    workflow::run_every_job(&mut world);
    world.set_variable("UREPO_PEER_COMMIT", "");
    let task: TaskAddress = "web:check".parse().expect("an address");
    let answers = world.run(async |sys| {
        let session = session::empty(sys);
        let records = TrustedRecords::new(&session).expect("the workspace loads");
        let live = records
            .compatible(sys, &task, &commit(TESTED), &commit("abcd1234"))
            .await?;
        let other = records
            .compatible(sys, &task, &commit(TESTED), &commit("beef0000"))
            .await?;
        Ok::<_, ReleaseError>((live, other))
    });
    assert_eq!(
        answers
            .finished()
            .expect("not killed")
            .expect("the records can be read"),
        (true, false)
    );
}

/// A commit from before the root file moved into `.urepo` is refused with
/// the error that says where the root file lives now: no release can have
/// tested it, so nothing reads its old layout.
#[test]
fn a_commit_with_the_root_file_in_the_old_place_is_refused() {
    let mut old = workflow::tree(&WEB);
    let at = old
        .iter()
        .position(|(path, _)| path == ".urepo/urepo.toml")
        .expect("the tree has a root file");
    let (_, root) = old.remove(at);
    old.push(("urepo.toml".to_owned(), root));
    let mut commits = commits(&WEB);
    commits.insert("01d01d01".to_owned(), old);
    let mut world = workflow::machine_with(9, Branch::Main, commits);
    world::write(&mut world, &WEB);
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
