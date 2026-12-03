//! The world of the check workflow's tests: the `cloud` workspace with a
//! remote store, on runners that share one simulated bucket, with a
//! scripted git that checks out the trees of commits, and the commands of
//! `urepo ci`. Its tasks run the `fake` script of [`super::process`].

use std::collections::BTreeMap;
use std::path::PathBuf;

use urepo_core::ci::{CiJobsView, CiRunView};
use urepo_core::run::Unobserved;
use urepo_core::{Error, ci};
use urepo_sys::Sys;
use urepo_sys::sim::{Behaviour, Bucket, Invocation, World};

use super::process;
use super::session;
use super::store::{self, BASE, Job, MAIN, PULL_REQUEST};
use super::world;

/// The commit every machine has checked out.
pub(crate) const HEAD: &str = "b0b0b0b0";

/// The file `GITHUB_OUTPUT` names.
pub(crate) const OUTPUT: &str = "/runner/output";

/// The file `GITHUB_STEP_SUMMARY` names.
pub(crate) const SUMMARY: &str = "/runner/summary";

/// The `cloud` workspace: Core; Hub, which builds on Core and nests its
/// API, whose test runs on the self-hosted `linux-8cpu`; and Portal, which builds on Core.
/// Hub and Portal release to `prod`.
pub(crate) const CLOUD: [(&str, &str); 10] = [
    (
        ".urepo/urepo.toml",
        r#"[workspace]
name    = "cloud"
urepo = "0.1.0"

[store]
remote = "s3://bucket"

[environment.prod]
source = "main"
"#,
    ),
    (".gitignore", "out/\n.urepo/local/\n"),
    (
        "packages/core/urepo.toml",
        r#"[project]
name = "core"

[task.build]
run     = "fake core-build in=src.txt out=out/core.txt"
outputs = ["out/core.txt"]

[task.test]
run   = "fake core-test in=src.txt"
after = ["build"]
"#,
    ),
    ("packages/core/src.txt", "fn core\n"),
    (
        "apps/hub/urepo.toml",
        r#"[project]
name    = "hub"
depends = ["core"]

[task.build]
run     = "fake hub-build in=main.txt in=../../packages/core/out/core.txt out=out/hub.txt"
after   = ["^build"]
inputs  = ["."]
outputs = ["out/hub.txt"]

[task.test]
run    = "fake hub-test in=out/hub.txt failif=fail.txt"
after  = ["build"]
inputs = ["."]

[release.prod]
apply = "deploy hub {commit}"
"#,
    ),
    ("apps/hub/main.txt", "fn hub\n"),
    (
        "apps/hub/api/urepo.toml",
        r#"[project]
name = "hub/api"

[task.test]
run      = "fake api-test in=handler.txt"
runner   = "linux-8cpu"
platform = "linux-x86_64"
"#,
    ),
    ("apps/hub/api/handler.txt", "fn handler\n"),
    (
        "apps/portal/urepo.toml",
        r#"[project]
name    = "portal"
depends = ["core"]

[task.build]
run     = "fake portal-build in=page.txt in=../../packages/core/out/core.txt out=out/portal.txt"
after   = ["^build"]
inputs  = ["."]
outputs = ["out/portal.txt"]

[task.test]
run    = "fake portal-test in=out/portal.txt failif=fail.txt"
after  = ["build"]
inputs = ["."]

[release.prod]
apply = "deploy portal {commit}"
"#,
    ),
    ("apps/portal/page.txt", "page\n"),
];

/// A runner of workflow run 100 on `branch`, with the `cloud` workspace,
/// an empty bucket, and `commits` as the trees `git worktree add` checks
/// out, by commit.
pub(crate) fn machine(seed: u64, branch: Job) -> World {
    machine_with(seed, branch, Commits::default())
}

/// The trees of commits, by commit, each as files relative to the root.
pub(crate) type Commits = BTreeMap<String, Vec<(String, String)>>;

/// As [`machine`], with the trees of `commits`.
pub(crate) fn machine_with(seed: u64, branch: Job, commits: Commits) -> World {
    let mut world = World::new(seed);
    world.serve(
        BASE,
        Bucket::new(BASE)
            .allow_read(MAIN, "")
            .allow_read(PULL_REQUEST, "")
            .allow_write(MAIN, "trusted/"),
    );
    world.set_variable("AWS_ENDPOINT_URL", "https://s3.test");
    world.set_variable("AWS_SECRET_ACCESS_KEY", "SECRET");
    world.set_variable("GITHUB_OUTPUT", OUTPUT);
    world.set_variable("GITHUB_STEP_SUMMARY", SUMMARY);
    let key = match branch {
        Job::Main => MAIN,
        Job::PullRequest => PULL_REQUEST,
    };
    world.set_variable("AWS_ACCESS_KEY_ID", key);
    store::job_of(&mut world, branch);
    world::write(&mut world, &CLOUD);
    serve(&mut world, commits);
    world
}

/// The `cloud` workspace with `changes`, as the tree of a commit.
pub(crate) fn tree(changes: &[(&str, &str)]) -> Vec<(String, String)> {
    let mut files: BTreeMap<String, String> = CLOUD
        .iter()
        .map(|(path, text)| ((*path).to_owned(), (*text).to_owned()))
        .collect();
    for (path, text) in changes {
        files.insert((*path).to_owned(), (*text).to_owned());
    }
    files.into_iter().collect()
}

/// Answers git: `rev-parse`, `worktree add` with the tree of the commit
/// from `commits`, and every other command with success; and `fake` scripts.
fn serve(world: &mut World, commits: Commits) {
    world.process(move |invocation| {
        if invocation.command.program != "git" {
            return None;
        }
        Some(git(invocation, &commits))
    });
    process::serve(world);
}

/// What a scripted git does.
fn git(invocation: &Invocation<'_>, commits: &Commits) -> Behaviour {
    let arguments: Vec<&str> = invocation
        .command
        .arguments
        .iter()
        .map(String::as_str)
        .collect();
    match arguments.as_slice() {
        ["rev-parse", "--show-prefix"] => Behaviour::exit(0).stdout("\n"),
        ["rev-parse", "HEAD"] => Behaviour::exit(0).stdout(format!("{HEAD}\n")),
        ["worktree", "add", "--detach", path, commit] => match commits.get(*commit) {
            Some(files) => {
                let mut behaviour = Behaviour::exit(0);
                for (file, text) in files {
                    behaviour = behaviour.writes(PathBuf::from(path).join(file), text.clone());
                }
                behaviour
            }
            None => Behaviour::exit(128).stderr(format!("fatal: invalid reference: {commit}\n")),
        },
        _ => Behaviour::exit(0),
    }
}

/// `urepo ci jobs`.
pub(crate) async fn jobs(sys: &dyn Sys) -> Result<CiJobsView, Error> {
    ci::jobs(&session::empty(sys)).await
}

/// `urepo ci run <runner>`.
pub(crate) async fn run(sys: &dyn Sys, runner: &str) -> Result<CiRunView, Error> {
    ci::run(&session::empty(sys), runner, &Unobserved).await
}

/// Runs `urepo ci jobs` and then `urepo ci run` for each runner it printed,
/// in `world`, and returns the runners.
pub(crate) fn run_every_job(world: &mut World) -> Vec<String> {
    let view = world::finished(world.run(async |sys| jobs(sys).await));
    let runners: Vec<String> = view.jobs.iter().map(|job| job.runner.clone()).collect();
    for runner in &runners {
        world::finished(world.run(async |sys| run(sys, runner).await));
    }
    runners
}
