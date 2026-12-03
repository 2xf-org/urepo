//! Every git command of `Repository`, through its `History` seam where it
//! has one, answered by a scripted process. Git is never
//! started: each answer is what git prints, written by hand.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use urepo_core::git::Repository;
use urepo_core::model::Commit;
use urepo_core::release::{History, ReleaseError};
use urepo_core::{ExitStatus, Fault};
use urepo_sys::Command;
use urepo_sys::sim::{Behaviour, World};

const OLD: &str = "1111111111111111111111111111111111111111";
const MIDDLE: &str = "2222222222222222222222222222222222222222";
const NEW: &str = "3333333333333333333333333333333333333333";

fn commit(text: &str) -> Commit {
    text.parse().expect("the test writes a valid commit")
}

/// A world whose `git` answers each invocation with `script`, which gets
/// the arguments after `--literal-pathspecs`, and the commands it ran.
fn world(
    script: impl Fn(&[&str]) -> Option<Behaviour> + Send + 'static,
) -> (World, Arc<Mutex<Vec<Command>>>) {
    let mut world = World::new(5);
    world.set_variable("PATH", "/usr/bin");
    world.set_variable("HOME", "/home/ci");
    world.set_variable("GITHUB_TOKEN", "must-not-reach-git");
    let started = Arc::new(Mutex::new(Vec::new()));
    let log = Arc::clone(&started);
    world.process(move |invocation| {
        if invocation.command.program != "git" {
            return None;
        }
        log.lock()
            .expect("no test panics while holding the lock")
            .push(invocation.command.clone());
        let arguments: Vec<&str> = invocation
            .command
            .arguments
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(arguments[0], "--literal-pathspecs");
        script(&arguments[1..])
    });
    (world, started)
}

fn arguments(started: &Mutex<Vec<Command>>) -> Vec<Vec<String>> {
    started
        .lock()
        .expect("no test panics while holding the lock")
        .iter()
        .map(|command| command.arguments[1..].to_vec())
        .collect()
}

fn commits(
    world: &mut World,
    from: Option<&Commit>,
    to: &Commit,
    paths: &[&str],
) -> Result<Vec<Commit>, ReleaseError> {
    let repository = Repository::new(Path::new("/work"));
    let paths: Vec<PathBuf> = paths.iter().map(PathBuf::from).collect();
    world
        .run(async |sys| History::commits(&repository, sys, from, to, &paths).await)
        .finished()
        .expect("the run is not killed")
}

fn reason(error: ReleaseError) -> String {
    match error {
        ReleaseError::History { reason } => reason,
        other => panic!("expected a history error, got {other}"),
    }
}

#[test]
fn commits_between_two_commits_that_touch_folders_are_listed_newest_first() {
    let (mut world, started) = world(|arguments| {
        (arguments[0] == "log").then(|| Behaviour::exit(0).stdout(format!("{NEW}\n{MIDDLE}\n")))
    });
    let listed = commits(
        &mut world,
        Some(&commit(OLD)),
        &commit(NEW),
        &["hub/api", "hub/db"],
    )
    .expect("git answers");
    assert_eq!(listed, [commit(NEW), commit(MIDDLE)]);
    assert_eq!(
        arguments(&started),
        [[
            "log",
            "--format=%H",
            &format!("{OLD}..{NEW}"),
            "--",
            "hub/api",
            "hub/db"
        ]]
    );
}

#[test]
fn without_a_lower_bound_or_with_the_whole_repository_the_command_is_plain() {
    let (mut world, started) = world(|_| Some(Behaviour::exit(0).stdout(format!("{NEW}\n"))));
    commits(&mut world, None, &commit(NEW), &[""]).expect("git answers");
    commits(&mut world, None, &commit(NEW), &[]).expect("git answers");
    assert_eq!(
        arguments(&started),
        [["log", "--format=%H", NEW], ["log", "--format=%H", NEW]]
    );
}

#[test]
fn git_runs_in_the_workspace_root_with_only_the_variables_it_needs() {
    let (mut world, started) = world(|_| Some(Behaviour::exit(0)));
    commits(&mut world, None, &commit(NEW), &["hub"]).expect("git answers");
    let command = started.lock().expect("no panic")[0].clone();
    assert_eq!(command.folder, Path::new("/work"));
    let names: Vec<&str> = command.variables.keys().map(String::as_str).collect();
    assert_eq!(names, ["GIT_TERMINAL_PROMPT", "HOME", "LC_ALL", "PATH"]);
}

#[test]
fn a_line_that_is_not_a_commit_is_an_error_and_never_skipped() {
    let (mut world, _) = world(|_| Some(Behaviour::exit(0).stdout(format!("{NEW}\nwarning: x\n"))));
    let error = commits(&mut world, None, &commit(NEW), &["hub"]).expect_err("garbage");
    assert!(reason(error).contains("`warning: x` where a commit was expected"));
}

#[test]
fn a_shallow_clone_that_lacks_a_commit_is_told_to_fetch_everything() {
    let (mut world, _) = world(|_| {
        Some(Behaviour::exit(128).stderr(format!("fatal: Invalid revision range {OLD}..{NEW}\n")))
    });
    let error =
        commits(&mut world, Some(&commit(OLD)), &commit(NEW), &["hub"]).expect_err("shallow");
    let reason = reason(error);
    assert!(reason.contains("fetch-depth: 0"), "{reason}");
    assert!(reason.contains("Invalid revision range"), "{reason}");
}

#[test]
fn a_missing_git_says_to_install_it() {
    let mut world = World::new(5);
    world.set_variable("PATH", "/usr/bin");
    let error = commits(&mut world, None, &commit(NEW), &["hub"]).expect_err("no git");
    assert_eq!(
        error.exit_status(),
        ExitStatus::Invalid,
        "a missing program is the caller's machine, not urepo, at fault"
    );
    let ReleaseError::Setup { reason } = error else {
        panic!("expected the caller's setup to be wrong, got {error}");
    };
    assert!(reason.contains("install git and put it on the PATH"));
}

fn on_branch(world: &mut World, branch: &str) -> Result<Option<Commit>, ReleaseError> {
    let repository = Repository::new(Path::new("/work"));
    let named = commit(&OLD[..8]);
    world
        .run(async |sys| History::on_branch(&repository, sys, &named, branch).await)
        .finished()
        .expect("the run is not killed")
}

/// A git that knows the commit `OLD` by its abbreviation, has
/// `refs/remotes/origin/main` or only `refs/heads/main` when `branch`, and
/// answers `merge-base` with `status`.
fn branch_world(remote: bool, branch: bool, status: i32) -> (World, Arc<Mutex<Vec<Command>>>) {
    world(move |arguments| match arguments {
        ["rev-parse", "--verify", "--quiet", revision] => {
            if revision.starts_with(&OLD[..8]) {
                return Some(Behaviour::exit(0).stdout(format!("{OLD}\n")));
            }
            let found = branch
                && if remote {
                    *revision == "refs/remotes/origin/main^{commit}"
                } else {
                    *revision == "refs/heads/main^{commit}"
                };
            Some(if found {
                Behaviour::exit(0).stdout(format!("{NEW}\n"))
            } else {
                Behaviour::exit(1)
            })
        }
        ["merge-base", "--is-ancestor", ..] => {
            Some(Behaviour::exit(status).stderr(if status > 1 {
                "fatal: Not a valid commit name\n"
            } else {
                ""
            }))
        }
        _ => None,
    })
}

#[test]
fn a_commit_on_the_branch_is_named_in_full_and_asked_of_the_remote_branch_first() {
    let (mut world, started) = branch_world(true, true, 0);
    assert_eq!(
        on_branch(&mut world, "main").expect("git answers"),
        Some(commit(OLD))
    );
    assert_eq!(
        arguments(&started)[2],
        ["merge-base", "--is-ancestor", OLD, NEW]
    );
    assert_eq!(arguments(&started).len(), 3);
}

#[test]
fn a_commit_that_is_not_an_ancestor_is_not_on_the_branch() {
    let (mut world, _) = branch_world(true, true, 1);
    assert_eq!(on_branch(&mut world, "main").expect("git answers"), None);
}

#[test]
fn a_commit_the_clone_does_not_know_is_not_on_the_branch() {
    let (mut world, _) = world(|_| Some(Behaviour::exit(1)));
    assert_eq!(on_branch(&mut world, "main").expect("git answers"), None);
}

#[test]
fn without_the_remote_branch_the_local_branch_answers() {
    let (mut world, started) = branch_world(false, true, 0);
    assert!(
        on_branch(&mut world, "main")
            .expect("git answers")
            .is_some()
    );
    assert_eq!(arguments(&started).len(), 4);
}

#[test]
fn a_clone_without_the_branch_is_told_to_fetch() {
    let (mut world, _) = branch_world(true, false, 0);
    let reason = reason(on_branch(&mut world, "main").expect_err("no branch"));
    assert!(reason.contains("fetch-depth: 0"), "{reason}");
}

#[test]
fn a_comparison_git_cannot_make_is_an_error_and_not_false() {
    let (mut world, _) = branch_world(true, true, 128);
    let reason = reason(on_branch(&mut world, "main").expect_err("missing commit"));
    assert!(reason.contains("fetch-depth: 0"), "{reason}");
}

#[test]
fn the_origin_is_the_address_git_prints() {
    let (mut world, started) =
        world(|_| Some(Behaviour::exit(0).stdout("git@github.com:acme/shop.git\n")));
    let repository = Repository::new(Path::new("/work"));
    let origin = world
        .run(async |sys| repository.origin(sys).await)
        .finished()
        .expect("the run is not killed")
        .expect("git answers");
    assert_eq!(origin, "git@github.com:acme/shop.git");
    assert_eq!(arguments(&started), [["remote", "get-url", "origin"]]);
}

#[test]
fn a_repository_without_an_origin_says_so() {
    let (mut world, _) =
        world(|_| Some(Behaviour::exit(2).stderr("error: No such remote 'origin'\n")));
    let repository = Repository::new(Path::new("/work"));
    let error = world
        .run(async |sys| repository.origin(sys).await)
        .finished()
        .expect("the run is not killed")
        .expect_err("no origin");
    assert!(
        error.to_string().contains("No such remote 'origin'"),
        "{error}"
    );
}
