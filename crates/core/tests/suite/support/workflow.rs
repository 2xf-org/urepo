//! The world of the check workflow's tests: the `cloud` workspace with a
//! remote store, on runners that share one simulated bucket, with a
//! scripted git that checks out the trees of commits, and the commands of
//! `urepo ci`. Its tasks run the `fake` script of [`super::process`].

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use urepo_core::ci::{CiJobsView, CiResultView, CiRunView, PullRequestComment, TrustedRecords};
use urepo_core::release::{Answer, Capabilities};
use urepo_core::run::Unobserved;
use urepo_core::{Error, ci};
use urepo_sys::Sys;
use urepo_sys::sim::{Behaviour, Bucket, Invocation, World};

use super::process;
use super::release::{FakeGitHub, FakeHistory, Shared};
use super::session;
use super::store::{self, BASE, MAIN, PULL_REQUEST};
use super::world;

/// The commit every machine has checked out.
pub(crate) const HEAD: &str = "b0b0b0b0";

/// The file `GITHUB_OUTPUT` names.
pub(crate) const OUTPUT: &str = "/runner/output";

/// The `cloud` workspace: Core; Hub, which builds on Core and nests its
/// API, whose test runs on `linux-8cpu`; and Portal, which builds on Core.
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
run    = "fake api-test in=handler.txt"
runner = "linux-8cpu"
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

/// Where a machine's jobs write.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Branch {
    /// A push to the main branch, which writes to `trusted`.
    Main,
    /// Pull request 7 from a branch of the repository, which writes to `pr/7`.
    PullRequest,
}

/// A runner of workflow run 100 on `branch`, with the `cloud` workspace,
/// an empty bucket, and `commits` as the trees `git worktree add` checks
/// out, by commit.
pub(crate) fn machine(seed: u64, branch: Branch) -> World {
    machine_with(seed, branch, Commits::default())
}

/// The trees of commits, by commit, each as files relative to the root.
pub(crate) type Commits = BTreeMap<String, Vec<(String, String)>>;

/// As [`machine`], with the trees of `commits`.
pub(crate) fn machine_with(seed: u64, branch: Branch, commits: Commits) -> World {
    let mut world = World::new(seed);
    world.serve(
        BASE,
        Bucket::new(BASE)
            .allow_read(MAIN, "")
            .allow_read(PULL_REQUEST, "")
            .allow_write(MAIN, "trusted/")
            .allow_write(PULL_REQUEST, "pr/7/"),
    );
    world.set_variable("AWS_ENDPOINT_URL", "https://s3.test");
    world.set_variable("AWS_SECRET_ACCESS_KEY", "SECRET");
    world.set_variable("GITHUB_ACTIONS", "true");
    world.set_variable("GITHUB_RUN_ID", "100");
    world.set_variable("GITHUB_RUN_ATTEMPT", "1");
    world.set_variable("GITHUB_OUTPUT", OUTPUT);
    match branch {
        Branch::Main => {
            world.set_variable("AWS_ACCESS_KEY_ID", MAIN);
            store::write_to(&mut world, "trusted");
        }
        Branch::PullRequest => {
            world.set_variable("AWS_ACCESS_KEY_ID", PULL_REQUEST);
            store::write_to(&mut world, "pr/7");
        }
    }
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

/// `urepo ci jobs`, with a GitHub on which nothing is live.
pub(crate) async fn jobs(sys: &dyn Sys) -> Result<CiJobsView, Error> {
    let shared = Shared::default();
    let github = FakeGitHub::over(&shared);
    let history = FakeHistory::over(&shared);
    let session = session::empty(sys);
    let trusted = TrustedRecords::new(&session)?;
    let releases = Capabilities {
        github: &github,
        history: &history,
        trusted: &trusted,
    };
    ci::jobs(&session, releases).await
}

/// `urepo ci jobs`, with what a release reads.
pub(crate) async fn jobs_with(
    sys: &dyn Sys,
    releases: Capabilities<'_>,
) -> Result<CiJobsView, Error> {
    ci::jobs(&session::empty(sys), releases).await
}

/// `urepo ci run <id>`.
pub(crate) async fn run(sys: &dyn Sys, id: &str) -> Result<CiRunView, Error> {
    ci::run(&session::empty(sys), id, &Unobserved).await
}

/// `urepo ci result`, keeping the comment through `comment`.
pub(crate) async fn result(
    sys: &dyn Sys,
    comment: &dyn PullRequestComment,
) -> Result<CiResultView, Error> {
    ci::result(&session::empty(sys), comment).await
}

/// Runs `urepo ci jobs` and then `urepo ci run` for each job it printed, in
/// `world`, and returns the identifiers of the jobs.
pub(crate) fn run_every_job(world: &mut World) -> Vec<String> {
    let view = world::finished(world.run(async |sys| jobs(sys).await));
    let ids: Vec<String> = view.jobs.iter().map(|job| job.id.clone()).collect();
    for id in &ids {
        world::finished(world.run(async |sys| run(sys, id).await));
    }
    ids
}

/// One comment kept on a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Kept {
    pub(crate) pull_request: u64,
    pub(crate) marker: String,
    pub(crate) body: String,
    /// How many times it was written.
    pub(crate) writes: usize,
}

/// Keeps comments in memory, one per pull request and marker, as GitHub
/// keeps them; faked at the trait because the real client lives in
/// `urepo-ext`.
#[derive(Clone, Default)]
pub(crate) struct FakeComments {
    pub(crate) kept: Arc<Mutex<Vec<Kept>>>,
}

impl FakeComments {
    /// The comments kept so far.
    pub(crate) fn kept(&self) -> Vec<Kept> {
        self.kept.lock().expect("no test panics holding it").clone()
    }
}

impl PullRequestComment for FakeComments {
    fn keep<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        pull_request: u64,
        marker: &'call str,
        body: &'call str,
    ) -> Answer<'call, ()> {
        Box::pin(async move {
            let mut kept = self.kept.lock().expect("no test panics holding it");
            match kept
                .iter_mut()
                .find(|kept| kept.pull_request == pull_request && kept.marker == marker)
            {
                Some(found) => {
                    found.body = body.to_owned();
                    found.writes += 1;
                }
                None => kept.push(Kept {
                    pull_request,
                    marker: marker.to_owned(),
                    body: body.to_owned(),
                    writes: 1,
                }),
            }
            Ok(())
        })
    }
}
