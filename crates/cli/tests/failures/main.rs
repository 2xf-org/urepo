//! Contract C4: what urepo must do when something goes wrong.
//!
//! One test for each row of the table "The failure cases" of
//! `design/PLAN.md`, and one for each case that the review of the slice
//! found. Each test sets up its situation on `acme` or on a fixture of
//! `tests/fixtures`, runs the real `urepo`, and checks what urepo did. A
//! test that today's urepo does not pass is ignored with the step of the
//! plan that makes it pass, or with `integration` and the steps that it
//! needs. Each track keeps its cases in its own file.

#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test makes a real repository, starts the real urepo, and serves a simulated GitHub"
)]

mod checks;
mod deploys;
mod integration;
mod js;
mod projects;
mod services;
#[expect(dead_code, reason = "each test target uses a part of the support")]
#[path = "../support/mod.rs"]
mod support;
mod tasks;
mod workflows;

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
    let status = support::git_in(&repo.outside().join("home"))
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
