//! Contract C4: what urepo must do when something goes wrong.
//!
//! One test for each row of the table "The failure cases" of
//! `design/PLAN.md`, and one for each case that the review of the slice
//! found. Each test sets up its situation on `acme` or on a fixture of
//! `tests/fixtures`, runs the real `urepo`, and checks what urepo did. A
//! test that today's urepo does not pass is ignored with the workstream that
//! makes it pass.

#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test makes a real repository, starts the real urepo, and serves a simulated GitHub"
)]

#[expect(dead_code, reason = "each test target uses a part of the support")]
#[path = "../support/mod.rs"]
mod support;

use std::fs;
use std::path::Path;
use std::process::{Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::json;

use crate::support::{DEPLOY_JOB, Repo, Run};

/// The projects of `acme`.
const PROJECTS: [&str; 4] = ["a", "b", "c", "d"];

/// The environments of `acme`.
const ENVIRONMENTS: [&str; 3] = ["dev", "qa", "prod"];

/// `acme` as the example starts: every environment runs commit `8d2c7f0`
/// of each project, and each task ran one time.
fn started() -> Repo {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run"]));
    let sha = repo.head();
    repo.github.mark(&sha, &PROJECTS);
    for project in ["a", "b", "c"] {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    repo
}

/// `acme` where `c` changed in `3e1f0c2`, its check passed, and `dev` runs
/// it.
fn c_in_dev() -> Repo {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    passes(&repo.deploy_job(&["deploy", "all@dev"]));
    repo
}

/// Checks that `run` passed.
fn passes(run: &Run) {
    assert_eq!(run.status, 0, "urepo failed:\n{}", run.both());
}

/// The line of the task `task` in the output of a run.
fn row<'out>(out: &'out str, task: &str) -> &'out str {
    out.lines()
        .find(|line| line.split_whitespace().next() == Some(task))
        .unwrap_or_else(|| panic!("no row for {task} in:\n{out}"))
}

/// The state of the task `task` in the output of a run: `ran`, `cached`,
/// `failed`, `skipped`, or `would`.
fn state<'out>(out: &'out str, task: &str) -> &'out str {
    row(out, task).split_whitespace().nth(1).unwrap_or_default()
}

/// Waits until `done` is true, for at most 30 seconds.
fn wait_until(what: &str, done: impl Fn() -> bool) {
    let start = Instant::now();
    while !done() {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "{what} did not happen"
        );
        thread::sleep(Duration::from_millis(50));
    }
}

/// A shallow clone of the branch `branch` of `repo` with only its newest
/// commit, in `name` beside it.
fn shallow_clone(repo: &Repo, branch: &str, name: &str) -> std::path::PathBuf {
    let clone = repo.outside().join(name);
    let status = Command::new("git")
        .args([
            "clone",
            "-q",
            "--depth",
            "1",
            "--single-branch",
            "--branch",
            branch,
        ])
        .arg(format!("file://{}", repo.root().display()))
        .arg(&clone)
        .status()
        .expect("git starts");
    assert!(status.success());
    clone
}

// What changed ----------------------------------------------------------------

/// A manifest cannot be read: urepo fails that project, skips each project
/// that needs it, and runs the others.
#[test]
#[ignore = "K1: not built yet"]
fn a_manifest_that_cannot_be_read_fails_only_its_project() {
    let mut repo = Repo::fixture("large");
    repo.write(
        "ml/packages/datasets/pyproject.toml",
        "[project\nname = \"datasets\n",
    );
    repo.commit("broken");
    let run = repo.urepo(&["run", "test"]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert_eq!(state(&run.out, "datasets:test"), "failed");
    for needs in ["features", "train", "eval", "serve"] {
        assert_eq!(
            state(&run.out, &format!("{needs}:test")),
            "skipped",
            "{needs}"
        );
    }
    for other in ["common:test", "types:test", "dashboard:test", "ui:test"] {
        assert_eq!(state(&run.out, other), "ran", "{other}");
    }
    assert!(
        !run.out.contains("cached"),
        "a task that urepo could not check is never cached"
    );
}

/// A lockfile has a form that the extension does not know: urepo counts the
/// whole lockfile as an input of each project that it covers.
#[test]
#[ignore = "E3: not built yet"]
fn a_lockfile_of_an_unknown_form_reruns_every_project_of_it() {
    let mut repo = Repo::fixture("sites");
    passes(&repo.urepo(&["run", "test"]));
    let lock = repo.read("package-lock.json");
    repo.write(
        "package-lock.json",
        &lock.replace("\"lockfileVersion\": 3", "\"lockfileVersion\": 1"),
    );
    repo.commit("old lock");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for project in [
        "north.org",
        "south.org",
        "east.dev",
        "west.fund",
        "central.design",
        "ui",
        "content",
    ] {
        assert_eq!(
            state(&run.out, &format!("{project}:test")),
            "ran",
            "{project}"
        );
    }
    for crate_name in ["axle-core", "axle-io", "axle-cli", "axle-check"] {
        assert_eq!(
            state(&run.out, &format!("{crate_name}:test")),
            "cached",
            "{crate_name}"
        );
    }
}

/// A change to the root lockfile reruns only the projects that use the
/// changed package.
#[test]
#[ignore = "E3: not built yet"]
fn a_change_to_the_root_lockfile_reruns_only_the_projects_that_use_the_package() {
    let mut repo = Repo::fixture("sites");
    passes(&repo.urepo(&["run", "test"]));
    let lock = repo.read("package-lock.json");
    repo.write(
        "package-lock.json",
        &lock
            .replace("shortid-lite-1.0.9.tgz", "shortid-lite-1.0.10.tgz")
            .replacen("\"version\": \"1.0.9\"", "\"version\": \"1.0.10\"", 1),
    );
    repo.commit("bump");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    assert_eq!(state(&run.out, "west.fund:test"), "ran");
    for project in [
        "north.org",
        "south.org",
        "east.dev",
        "central.design",
        "ui",
        "content",
    ] {
        assert_eq!(
            state(&run.out, &format!("{project}:test")),
            "cached",
            "{project}"
        );
    }
}

/// CI has a shallow clone, and the commit to compare with is not in it:
/// urepo runs every check task, and says why.
#[test]
#[ignore = "K2: not built yet"]
fn a_shallow_clone_runs_every_check_task_and_says_why() {
    let mut repo = started();
    repo.git(&["checkout", "-q", "-b", "feature"]);
    repo.append("c/index.html", "<p>new</p>\n");
    repo.commit("3e1f0c2");
    let clone = shallow_clone(&repo, "feature", "clone");
    let home = repo.outside().join("ci-home");
    fs::create_dir_all(&home).expect("a folder is made");
    let home = home.display().to_string();
    let run = repo.run_in(
        &clone,
        &["run", "--dry-run"],
        &[
            ("CI", "true"),
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_EVENT_NAME", "pull_request"),
            ("GITHUB_REF", "refs/pull/1/merge"),
            ("GITHUB_BASE_REF", "main"),
            ("GITHUB_HEAD_REF", "feature"),
            ("HOME", &home),
        ],
    );
    passes(&run);
    assert!(
        run.both().contains("is not in this clone"),
        "{}",
        run.both()
    );
    for task in [
        "a:test", "a:lint", "b:test", "b:lint", "c:build", "c:test", "c:lint", "d:test", "d:lint",
    ] {
        assert_eq!(state(&run.out, task), "would", "{task}");
    }
}

/// A commit renames a project: urepo tests each project that needed it, and
/// keeps no record of the old name.
#[test]
fn a_renamed_project_reruns_what_needs_it_and_leaves_nothing_behind() {
    let mut repo = started();
    repo.git(&["mv", "d", "prices"]);
    for project in ["a", "b"] {
        repo.replace(
            &format!("{project}/pyproject.toml"),
            "path = \"../d\"",
            "path = \"../prices\"",
        );
    }
    repo.commit("rename");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for task in ["prices:test", "a:test", "b:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
    assert!(!run.out.contains("d:test"), "{}", run.out);
    let list = repo.urepo(&["list"]);
    assert!(
        !list.out.lines().any(|line| line.starts_with("d ")),
        "{}",
        list.out
    );
    let run = repo.urepo(&["run", "d:test"]);
    assert_eq!(run.status, 2, "{}", run.both());
}

/// A commit deletes a project: urepo tests each project that needed it.
#[test]
fn a_deleted_project_reruns_what_needs_it() {
    let mut repo = started();
    repo.remove("d");
    for project in ["a", "b"] {
        repo.write(
            &format!("{project}/pyproject.toml"),
            &format!("[project]\nname         = \"{project}\"\ndependencies = []\n"),
        );
    }
    repo.commit("delete");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for task in ["a:test", "b:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
    assert!(!run.out.contains("d:test"), "{}", run.out);
}

// The run ---------------------------------------------------------------------

/// A person stops a run while a task hangs: urepo ends every task and its
/// children, and records nothing for them.
#[test]
fn a_stop_ends_every_task_and_its_children_and_records_nothing() {
    let repo = Repo::acme();
    repo.hang("d");
    let mut child = repo
        .command(&repo.root(), &["run", "test"], &[])
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("urepo starts");
    let pid_file = repo.outside().join("flags/d.child");
    wait_until("the task of d starts its child", || pid_file.is_file());
    let status = Command::new("kill")
        .args(["-INT", &child.id().to_string()])
        .status()
        .expect("kill starts");
    assert!(status.success());
    let _ = child.wait();
    wait_until("the child of the task ends", || !repo.child_runs("d"));
    repo.heal("d");
    let run = repo.urepo(&["run", "d:test"]);
    passes(&run);
    assert_eq!(
        state(&run.out, "d:test"),
        "ran",
        "nothing was recorded for d:test"
    );
}

/// The bucket does not answer: urepo runs the task, and warns one time.
#[test]
#[ignore = "K4: not built yet"]
fn a_bucket_that_does_not_answer_runs_the_tasks_and_warns_one_time() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[cache]\nbucket   = \"s3://acme-cache\"\nendpoint = \"http://127.0.0.1:9\"\n",
    );
    repo.commit("bucket");
    let run = repo.urepo_with(
        &["run", "test"],
        &[
            ("AWS_ACCESS_KEY_ID", "acme"),
            ("AWS_SECRET_ACCESS_KEY", "acme"),
        ],
    );
    passes(&run);
    for task in ["a:test", "b:test", "c:test", "d:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
    assert_eq!(run.err.matches("does not answer").count(), 1, "{}", run.err);
}

/// An entry of the cache is damaged: urepo runs the task, and does not
/// fail.
#[test]
fn a_damaged_entry_of_the_cache_counts_as_not_there() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run", "test"]));
    damage(&repo.outside().join("home/.urepo/cache"));
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
    for task in ["a:test", "b:test", "c:test", "d:test"] {
        assert_eq!(state(&run.out, task), "ran", "{task}");
    }
}

/// Writes nonsense over each file below `folder`.
fn damage(folder: &Path) {
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            damage(&path);
        } else {
            fs::write(&path, b"\x00not what was kept").expect("a file is written");
        }
    }
}

/// Two runs start in one checkout at the same time: each task runs at most
/// one time.
#[test]
#[ignore = "K3: not built yet"]
fn two_runs_at_the_same_time_run_each_task_one_time() {
    let repo = Repo::acme();
    for project in PROJECTS {
        repo.slow(project);
    }
    let children: Vec<_> = (0..2)
        .map(|_| {
            repo.command(&repo.root(), &["run", "test"], &[])
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .expect("urepo starts")
        })
        .collect();
    for mut child in children {
        assert!(child.wait().expect("urepo ends").success());
    }
    for project in PROJECTS {
        let runs = repo
            .calls()
            .iter()
            .filter(|call| call.ends_with(&format!("(in {project})")) && !call.starts_with("done"))
            .filter(|call| call.contains(" test") || call.contains("pytest"))
            .count();
        assert_eq!(
            runs,
            1,
            "{project}:test ran {runs} times: {:?}",
            repo.calls()
        );
    }
}

// The check -------------------------------------------------------------------

/// The check workflow that `urepo init` writes, after a first commit.
fn check_workflow() -> String {
    let mut repo = Repo::acme();
    passes(&repo.urepo(&["init"]));
    repo.commit("init");
    repo.read(".github/workflows/check.yml")
}

/// The lines of the job `job` of a workflow.
fn job(workflow: &str, job: &str) -> String {
    let start = format!("  {job}:");
    let mut lines = workflow.lines().skip_while(|line| *line != start);
    let mut text = String::new();
    if let Some(first) = lines.next() {
        text.push_str(first);
        text.push('\n');
    }
    for line in lines {
        if line.starts_with("  ") && !line.starts_with("   ") && line.trim_end().ends_with(':') {
            break;
        }
        text.push_str(line);
        text.push('\n');
    }
    text
}

/// A job is cancelled, or never starts: the required check fails.
#[test]
#[ignore = "E7: not built yet"]
fn a_job_that_is_cancelled_or_never_starts_fails_the_required_check() {
    let workflow = check_workflow();
    let result = job(&workflow, "result");
    assert!(
        !result.is_empty(),
        "the workflow has a job named result:\n{workflow}"
    );
    assert!(
        result.contains("always()"),
        "result runs when a job is cancelled:\n{result}"
    );
    for state in ["failure", "cancelled", "skipped"] {
        assert!(result.contains(state), "result fails on {state}:\n{result}");
    }
    assert!(!result.contains("continue-on-error"), "{result}");
}

/// A pull request comes from a fork: it gets no secret, and writes no mark
/// and no cache.
#[test]
#[ignore = "E7: not built yet"]
fn a_pull_request_from_a_fork_gets_no_secret_and_writes_nothing() {
    let workflow = check_workflow();
    assert!(!workflow.contains("pull_request_target"), "{workflow}");
    let lines: Vec<&str> = workflow.lines().collect();
    for (index, line) in lines.iter().enumerate() {
        let writes = line.contains("urepo-marks") || line.contains("cache/save");
        if writes {
            let guard = lines[index.saturating_sub(6)..index]
                .iter()
                .any(|line| line.contains("refs/heads/main") && line.contains("push"));
            assert!(
                guard,
                "line {} writes on a pull request too:\n{workflow}",
                index + 1
            );
        }
    }
    // A run in a job of a pull request from a fork writes no deployment.
    let repo = Repo::acme();
    let run = repo.urepo_with(
        &["run"],
        &[
            ("CI", "true"),
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_EVENT_NAME", "pull_request"),
            ("GITHUB_REF", "refs/pull/7/merge"),
            ("GITHUB_HEAD_REF", "fork-branch"),
        ],
    );
    passes(&run);
    assert!(repo.github.deployments("c", "dev").is_empty());
    assert!(repo.github.dispatches().is_empty());
}

// Deploys ---------------------------------------------------------------------

/// `run` fails halfway: urepo shows `failed`, claims nothing about what the
/// environment runs, and deploys again on the next request.
#[test]
fn a_run_that_fails_halfway_shows_failed_and_tries_again() {
    let repo = c_in_dev();
    passes(&repo.urepo(&["deploy", "c@qa"]));
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    repo.fail("c");
    let failed = repo.deploy_job(&["deploy", "c@qa", "--commit", &commit]);
    assert_eq!(failed.status, 1, "{}", failed.both());
    let deployments = repo.github.deployments("c", "qa");
    assert_eq!(
        deployments.last().map(|(_, state)| state.as_str()),
        Some("failure")
    );
    let status = repo.urepo(&["deploy"]);
    let line = row(&status.out, "c");
    assert!(line.contains("8d2c7f0   failed"), "{line}");
    repo.heal("c");
    passes(&repo.urepo(&["deploy", "c@qa"]));
    passes(&repo.deploy_job(&["deploy", "c@qa", "--commit", &commit]));
    let status = repo.urepo(&["deploy"]);
    assert!(!row(&status.out, "c").contains("failed"), "{}", status.out);
}

/// `verify` fails: the same, and the next environment stays closed for
/// that commit.
#[test]
#[ignore = "K6: not built yet"]
fn a_failed_verify_closes_the_next_environment() {
    let mut repo = started();
    repo.replace(
        "urepo.toml",
        "[project.c]\ndeploy = \"wrangler\"\n",
        "[project.c.deploy]\nuse    = \"wrangler\"\nverify = \"sh-task smoke {environment}\"\n",
    );
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    passes(&repo.deploy_job(&["deploy", "all@dev"]));
    passes(&repo.urepo(&["deploy", "c@qa"]));
    repo.fail("acme");
    let failed = repo.deploy_job(&["deploy", "c@qa", "--commit", &sha]);
    assert_eq!(failed.status, 1, "{}", failed.both());
    repo.heal("acme");
    assert!(row(&repo.urepo(&["deploy"]).out, "c").contains("failed"));
    let refused = repo.urepo(&["deploy", "c@prod", "--commit", &sha]);
    assert_eq!(refused.status, 1, "{}", refused.both());
    assert!(refused.err.contains("verify failed"), "{}", refused.err);
}

/// Two requests arrive for one project and one environment: urepo runs them
/// one after the other, never together.
#[test]
fn two_requests_for_one_environment_never_run_together() {
    let repo = c_in_dev();
    passes(&repo.urepo(&["deploy", "c@qa"]));
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    repo.slow("c");
    repo.forget_calls();
    let children: Vec<_> = (0..2)
        .map(|_| {
            repo.command(
                &repo.root(),
                &["deploy", "c@qa", "--commit", &commit],
                &DEPLOY_JOB,
            )
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .expect("urepo starts")
        })
        .collect();
    for mut child in children {
        let _ = child.wait();
    }
    let mut running = 0;
    for call in repo.calls() {
        if call.starts_with("wrangler deploy") {
            running += 1;
            assert_eq!(running, 1, "two deploys ran together: {:?}", repo.calls());
        } else if call.starts_with("done wrangler deploy") {
            running -= 1;
        }
    }
}

/// A request comes from a branch: urepo refuses it, with the reason.
#[test]
#[ignore = "E8: not built yet"]
fn a_request_from_a_branch_is_refused() {
    let repo = c_in_dev();
    let sha = repo.head();
    let run = repo.urepo_with(
        &["deploy", "c@qa", "--commit", &sha],
        &[
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_REF", "refs/heads/feature"),
            ("GITHUB_EVENT_NAME", "repository_dispatch"),
            (
                "GITHUB_WORKFLOW_REF",
                "acme/acme/.github/workflows/deploy.yml@refs/heads/feature",
            ),
        ],
    );
    assert_eq!(run.status, 1, "{}", run.both());
    assert!(run.err.contains("only main deploys"), "{}", run.err);
    assert_eq!(repo.github.deployments("c", "qa").len(), 1);
    assert!(
        repo.github.dispatches().is_empty(),
        "a branch requests nothing"
    );
}

/// An approval comes from a person who is not named: urepo refuses it,
/// with the reason.
#[test]
#[ignore = "K6: not built yet"]
fn an_approval_from_a_person_who_is_not_named_is_refused() {
    let mut repo = c_in_dev();
    repo.append("urepo.toml", "\n[environment.qa]\napprove = [\"mara\"]\n");
    repo.commit("approve");
    repo.login("ann");
    passes(&repo.urepo(&["deploy", "c@qa"]));
    let refused = repo.urepo(&["deploy", "c@qa", "--approve"]);
    assert_eq!(refused.status, 1, "{}", refused.both());
    assert!(refused.err.contains("mara"), "{}", refused.err);
    assert!(
        repo.github
            .deployments("c", "qa")
            .iter()
            .all(|(_, state)| state != "in_progress"),
        "nothing runs"
    );
}

/// `acme` with two more sites: `e` needs `c`, and `f` needs nothing. Each
/// environment runs commit `8d2c7f0` of each site.
fn with_two_more_sites() -> Repo {
    let mut repo = Repo::acme();
    for (site, dependencies) in [("e", r#", "dependencies": {"c": "file:../c"}"#), ("f", "")] {
        repo.write(
            &format!("{site}/package.json"),
            &format!(
                r#"{{"name": "{site}", "private": true, "scripts": {{"build": "vite build", "test": "vitest run"}}{dependencies}}}"#
            ),
        );
        repo.write(&format!("{site}/index.html"), &format!("<h1>{site}</h1>\n"));
        repo.write(
            &format!("{site}/wrangler.jsonc"),
            &format!(r#"{{"name": "{site}", "assets": {{"directory": "./dist"}}, "env": {{"dev": {{}}, "qa": {{}}, "prod": {{}}}}}}"#),
        );
        repo.append(
            "urepo.toml",
            &format!("\n[project.{site}]\ndeploy = \"wrangler\"\n"),
        );
    }
    let sha = repo.commit("8d2c7f0");
    passes(&repo.urepo(&["run"]));
    repo.github.mark(&sha, &["a", "b", "c", "d", "e", "f"]);
    for project in ["a", "b", "c", "e", "f"] {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    repo
}

/// `all@qa`, and one project fails: urepo deploys the others, except the
/// projects that need the failed one.
#[test]
fn all_at_qa_deploys_the_others_when_one_fails() {
    let mut repo = with_two_more_sites();
    repo.append("c/index.html", "<p>new</p>\n");
    repo.append("f/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &["a", "b", "c", "d", "e", "f"]);
    passes(&repo.deploy_job(&["deploy", "all@dev"]));
    repo.fail("c");
    let run = repo.deploy_job(&["deploy", "all@qa"]);
    assert_eq!(run.status, 1, "{}", run.both());
    let last = |project: &str| repo.github.deployments(project, "qa").last().cloned();
    assert_eq!(
        last("c").map(|(_, state)| state),
        Some("failure".to_owned())
    );
    assert_ne!(
        last("e").map(|(commit, _)| commit),
        Some(sha.clone()),
        "e needs c, and waits"
    );
    assert_eq!(
        last("f"),
        Some((sha.clone(), "success".to_owned())),
        "f goes on"
    );
}

/// The build of an old commit is gone: urepo says so, and makes it again
/// from that commit.
#[test]
#[ignore = "K5: not built yet"]
fn a_build_that_is_gone_is_made_again_from_its_commit() {
    let repo = c_in_dev();
    for environment in ["qa", "prod"] {
        passes(&repo.urepo(&["deploy", &format!("c@{environment}")]));
        let commit = repo
            .github
            .requested_commit()
            .expect("a request names its commit");
        passes(&repo.deploy_job(&["deploy", &format!("c@{environment}"), "--commit", &commit]));
    }
    let start = repo
        .git(&["rev-list", "--max-parents=0", "HEAD"])
        .trim()
        .to_owned();
    let builds = repo.calls_of("npm run build").len();
    let run = repo.deploy_job(&["deploy", "c@prod", "--commit", &start]);
    passes(&run);
    assert!(run.out.contains("is gone"), "{}", run.out);
    assert_eq!(
        repo.calls_of("npm run build").len(),
        builds + 1,
        "{:?}",
        repo.calls()
    );
    let sent = repo.calls_of("wrangler sends");
    assert_eq!(
        sent.last().map(String::as_str),
        Some("wrangler sends <h1>acme</h1> (in c)")
    );
}

// Services --------------------------------------------------------------------

/// Two worktrees run `urepo up` at the same moment: each one gets its own
/// ports.
#[test]
#[ignore = "K8: not built yet"]
fn two_worktrees_that_start_at_one_moment_get_their_own_ports() {
    let mut repo = Repo::acme();
    repo.write(
        "a/compose.yaml",
        "services:\n  db:\n    image: postgres:18\n    ports:\n      - \"${UREPO_PORT_A_DB}:5432\"\n",
    );
    repo.append(
        "urepo.toml",
        "\n[project.a.services]\ncompose = \"compose.yaml\"\nports   = [\"db\"]\n",
    );
    repo.commit("services");
    let other = repo.worktree("acme-2");
    let mut children: Vec<_> = [repo.root(), other]
        .iter()
        .map(|folder| {
            repo.command(folder, &["up", "a"], &[])
                .stdout(Stdio::piped())
                .stderr(Stdio::null())
                .spawn()
                .expect("urepo starts")
        })
        .collect();
    let mut ports = Vec::new();
    for child in &mut children {
        let mut line = String::new();
        let stdout = child.stdout.as_mut().expect("the output is piped");
        let mut reader = std::io::BufReader::new(stdout);
        std::io::BufRead::read_line(&mut reader, &mut line).expect("urepo prints a line");
        ports.push(support::ports(&line));
    }
    for mut child in children {
        let _ = child.kill();
        let _ = child.wait();
    }
    assert_eq!(ports[0].len(), 1, "{ports:?}");
    assert_ne!(ports[0], ports[1], "two worktrees share a port");
}

// What the review of the slice found ------------------------------------------

/// A task that is not a check task and has no outputs runs every time.
#[test]
fn a_task_that_is_not_a_check_task_and_has_no_outputs_runs_every_time() {
    let repo = Repo::acme();
    for _ in 0..2 {
        let run = repo.urepo(&["run", "c:dev"]);
        passes(&run);
        assert_eq!(state(&run.out, "c:dev"), "ran", "{}", run.out);
    }
}

/// A change to the command of `build` reruns `test`, which waits for it.
#[test]
fn a_change_to_the_command_of_build_reruns_test() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[project.c.task.test]\nrun   = \"npm run test\"\nafter = [\"build\"]\n",
    );
    repo.commit("after");
    passes(&repo.urepo(&["run", "c:test"]));
    repo.append(
        "urepo.toml",
        "\n[project.c.task.build]\nrun = \"npm run build -- --minify\"\n",
    );
    let run = repo.urepo(&["run", "c:test"]);
    passes(&run);
    assert_eq!(state(&run.out, "c:build"), "ran", "{}", run.out);
    assert_eq!(state(&run.out, "c:test"), "ran", "{}", run.out);
}

/// A change of the executable bit of a file reruns the tasks that read it.
#[test]
fn a_change_of_the_executable_bit_reruns() {
    let mut repo = Repo::acme();
    passes(&repo.urepo(&["run", "c:test"]));
    repo.chmod("c/index.html", 0o755);
    repo.commit("mode");
    let run = repo.urepo(&["run", "c:test"]);
    passes(&run);
    assert_eq!(state(&run.out, "c:test"), "ran", "{}", run.out);
}

/// A failed task is never cached.
#[test]
fn a_failed_task_is_never_cached() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["run", "d:test"]));
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.forget_calls();
    repo.fail("d");
    for _ in 0..2 {
        let run = repo.urepo(&["run", "d:test"]);
        assert_eq!(run.status, 1, "{}", run.both());
        assert_eq!(state(&run.out, "d:test"), "failed", "{}", run.out);
    }
    assert_eq!(repo.calls_of("uv run --locked pytest (in d)").len(), 2);
    repo.heal("d");
    let run = repo.urepo(&["run", "d:test"]);
    passes(&run);
    assert_eq!(state(&run.out, "d:test"), "ran", "{}", run.out);
}

/// A deploy never takes a build of a different commit than the one whose
/// checks passed.
#[test]
fn a_deploy_never_takes_the_build_of_another_commit() {
    let mut repo = started();
    repo.append("c/index.html", "<p>x</p>\n");
    let checked = repo.commit("3e1f0c2");
    repo.github.mark(&checked, &PROJECTS);
    repo.append("c/index.html", "<p>y</p>\n");
    repo.commit("5f1a9b3");
    let run = repo.deploy_job(&["deploy", "c@dev", "--commit", &checked]);
    assert_eq!(
        run.status,
        1,
        "dev takes the newest commit of main: {}",
        run.both()
    );
    assert!(
        run.err.contains("c@dev cannot take") && run.err.contains("fix: urepo deploy c@dev"),
        "{}",
        run.err
    );
    let sent = repo.calls_of("wrangler sends");
    assert!(sent.is_empty(), "a refused deploy sends nothing: {sent:?}");
    let run = repo.deploy_job(&["deploy", "all@dev"]);
    assert_eq!(
        run.status,
        1,
        "the newest commit of main has no check: {}",
        run.both()
    );
    assert!(
        !repo
            .calls_of("wrangler sends")
            .iter()
            .any(|call| call.contains("<p>y</p>")),
        "{:?}",
        repo.calls()
    );
}

/// A record in the forge that urepo cannot read is refused.
#[test]
fn a_malformed_record_in_the_forge_is_refused() {
    let repo = started();
    let sha = repo.head();
    repo.github.deployment(
        "c",
        "qa",
        &sha,
        json!({"build": 5, "keep": "c/dist"}),
        &["success"],
    );
    let run = repo.urepo(&["deploy"]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert!(
        run.err
            .contains("of c to qa names no build, so urepo trusts no deploy of it")
            && run
                .err
                .ends_with("  fix: remove that deployment on GitHub\n"),
        "{}",
        run.err
    );
}

/// An `auto` environment uses only its own secrets: the job of `dev` deploys
/// to `dev` only and asks for no other run, and the job of `qa`, which runs
/// after it in the same run with the secrets of `qa`, deploys what `dev`
/// made live.
#[test]
fn an_auto_environment_uses_only_its_own_secrets() {
    let mut repo = Repo::acme();
    repo.append("urepo.toml", "\n[environment.qa]\nauto = true\n");
    let sha = repo.commit("auto");
    repo.relabel(&sha, "8d2c7f0");
    passes(&repo.urepo(&["run"]));
    repo.github.mark(&sha, &PROJECTS);
    for project in ["a", "b", "c"] {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    let mut variables = DEPLOY_JOB.to_vec();
    variables.push(("CLOUDFLARE_API_TOKEN", "the-token-of-dev"));
    passes(&repo.urepo_with(&["deploy", "all@dev"], &variables));
    let deploys = repo.calls_of("wrangler deploy");
    assert!(
        !deploys.is_empty()
            && deploys
                .iter()
                .all(|call| call.starts_with("wrangler deploy --env dev ")),
        "{deploys:?}"
    );
    assert!(repo.github.requests().is_empty());
    let mut variables = DEPLOY_JOB.to_vec();
    variables.push(("CLOUDFLARE_API_TOKEN", "the-token-of-qa"));
    passes(&repo.urepo_with(&["deploy", "c@qa", "--commit", &sha], &variables));
    let deploys = repo.calls_of("wrangler deploy");
    assert!(
        deploys
            .last()
            .is_some_and(|call| call.starts_with("wrangler deploy --env qa ")),
        "{deploys:?}"
    );
    assert!(repo.github.requests().is_empty());
}

/// A link to a folder does not stop a run.
#[test]
fn a_link_to_a_folder_does_not_stop_a_run() {
    let mut repo = Repo::acme();
    repo.symlink("../d", "c/shared");
    repo.commit("link");
    let run = repo.urepo(&["run", "test"]);
    passes(&run);
}

/// The check job of `main` and a run on a laptop see the same projects.
#[test]
fn a_job_of_the_check_runs_what_a_laptop_runs() {
    let repo = Repo::acme();
    let laptop = repo.urepo(&["run", "--dry-run"]);
    let job = repo.check_job(&["run", "--dry-run"]);
    passes(&laptop);
    passes(&job);
    assert_eq!(laptop.out, job.out);
}

// The fixtures ----------------------------------------------------------------

/// The names of the rows of `urepo list` with `arguments`.
fn listed(repo: &Repo, arguments: &[&str]) -> Vec<String> {
    let run = repo.urepo(arguments);
    passes(&run);
    run.out
        .lines()
        .skip(1)
        .filter_map(|line| line.split("   ").next())
        .map(|name| name.trim().to_owned())
        .collect()
}

#[test]
#[ignore = "E1: not built yet"]
fn the_sites_fixture_has_four_crates_five_sites_and_two_packages() {
    let repo = Repo::fixture("sites");
    let mut names = listed(&repo, &["list"]);
    names.sort();
    assert_eq!(
        names,
        [
            "axle (4 crates)",
            "central.design",
            "content",
            "east.dev",
            "north.org",
            "south.org",
            "ui",
            "west.fund",
        ]
    );
}

#[test]
#[ignore = "E1: not built yet"]
fn the_large_fixture_names_two_folders_of_one_name_by_their_paths() {
    let repo = Repo::fixture("large");
    let engine = listed(&repo, &["list", "engine"]);
    assert_eq!(engine.len(), 20, "{engine:?}");
    assert!(engine.contains(&"crates/config".to_owned()), "{engine:?}");
    let web = listed(&repo, &["list", "web"]);
    assert!(web.contains(&"packages/config".to_owned()), "{web:?}");
}

/// The fixtures are what `generate.py` writes.
#[test]
fn the_fixtures_are_what_the_script_writes() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let copy = tempfile::tempdir().expect("a temporary folder opens");
    fs::copy(
        fixtures.join("generate.py"),
        copy.path().join("generate.py"),
    )
    .expect("the script copies");
    let python = Command::new("python3")
        .arg("-I")
        .arg(copy.path().join("generate.py"))
        .status();
    let Ok(status) = python else {
        return;
    };
    assert!(status.success());
    for fixture in ["sites", "large"] {
        let diff = Command::new("diff")
            .args(["-r", "-q"])
            .arg(fixtures.join(fixture).join("tree"))
            .arg(copy.path().join(fixture).join("tree"))
            .output()
            .expect("diff starts");
        assert!(
            diff.status.success(),
            "run python3 crates/cli/tests/fixtures/generate.py:\n{}",
            String::from_utf8_lossy(&diff.stdout)
        );
    }
}
