//! The outside world of a release, faked: the forge, the repository's history,
//! the trusted records, and the scheduler, all kept in one [`Ledger`] that
//! outlives the runs of a simulated world.
//!
//! Every call of a fake first waits a millisecond through the `Sys`, so each
//! call is a step of the trace: the simulator interleaves concurrent jobs at
//! every call, and a kill can land between any two.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures::future;
use urepo_core::config::Configuration;
use urepo_core::extension::Registry;
use urepo_core::graph::Graph;
use urepo_core::model::{
    Commit, DryRun, EnvironmentName, Gate, ProjectName, ReleaseAddress, TaskAddress,
};
use urepo_core::release::{
    Answer, Ask, Capabilities, CiApplyListView, CiApplyView, Forge, History, PastRelease,
    ReleaseError, ReleasePlanView, ReleaseState, Request, Scope, TaskRunner, TasksOutcome, Trusted,
    Waiver,
};
use urepo_core::session::Session;
use urepo_core::{Error, release};
use urepo_sys::sim::{Behaviour, Outcome, World};
use urepo_sys::{BoxFuture, Sys, Timestamp};

use super::extension::FakeExtension;
use super::session;
use super::world::ROOT;

/// The root file of the standard world: `staging` is automatic and `prod`
/// follows it.
pub(crate) const ROOT_FILE: &str = r#"[workspace]
name  = "sim"
urepo = "0.1.0"

[environment.staging]
source = "main"
auto   = true

[environment.prod]
after = "staging"
"#;

/// The project file of `name` in the standard world, with `depends`: it
/// takes part in `staging` and `prod`, and builds before a release to
/// `prod`.
pub(crate) fn project_file(name: &str, depends: &[&str]) -> String {
    let depends: Vec<String> = depends.iter().map(|name| format!("\"{name}\"")).collect();
    format!(
        r#"[project]
name    = "{name}"
depends = [{depends}]

[task.build]
run = "build {name}"

[release.staging]
apply = "deploy {{project}} {{environment}} {{commit}}"

[release.prod]
apply   = "deploy {{project}} {{environment}} {{commit}}"
plan    = "plan {{project}} '{{from}}' {{commit}}"
prepare = ["build"]
"#,
        depends = depends.join(", ")
    )
}

/// The standard world: three projects, `b` depending on `a`, in `staging`
/// and `prod`.
pub(crate) fn standard_files() -> Vec<(String, String)> {
    vec![
        (format!("{ROOT}/.urepo/urepo.toml"), ROOT_FILE.to_owned()),
        (format!("{ROOT}/a/urepo.toml"), project_file("a", &[])),
        (format!("{ROOT}/b/urepo.toml"), project_file("b", &["a"])),
        (format!("{ROOT}/c/urepo.toml"), project_file("c", &[])),
    ]
}

/// A commit with a recognisable number at its start, in full as git writes
/// it.
pub(crate) fn commit(number: u64) -> Commit {
    format!("{number:08x}{}", "0".repeat(32))
        .parse()
        .expect("forty hex digits are a commit")
}

/// The first commit of the main branch.
const MAIN_BASE: u64 = 0x1000_0000;

/// A commit of the main branch.
#[derive(Clone, Debug)]
pub(crate) struct MainCommit {
    pub(crate) id: Commit,
    /// The project folders it changes.
    pub(crate) changes: Vec<PathBuf>,
}

/// A GitHub deployment.
#[derive(Clone, Debug)]
pub(crate) struct Deployment {
    pub(crate) id: u64,
    pub(crate) environment: String,
    pub(crate) task: String,
    pub(crate) commit: Commit,
    /// The state of its newest status.
    pub(crate) state: ReleaseState,
    pub(crate) created: Timestamp,
    /// The run of the request its payload names.
    pub(crate) request: Option<u64>,
}

/// The variables that hold the credentials of the fake forge.
pub(crate) const TOKEN_VARIABLES: [&str; 2] = ["GITHUB_TOKEN", "GH_TOKEN"];

/// A run of the release workflow, whatever its conclusion. The fake forge
/// keeps a request the way GitHub does, in the name of a run.
#[derive(Clone, Debug)]
pub(crate) struct Run {
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) actor: String,
    pub(crate) branch: String,
    pub(crate) event: String,
    /// When it started.
    pub(crate) created: Timestamp,
    /// The head of the main branch when it started.
    pub(crate) head: Commit,
}

/// The name of the run that asks for `ask`.
pub(crate) fn run_name(ask: &Ask) -> String {
    let mut name = format!("release {}", ask.scope);
    if let Some(commit) = &ask.commit {
        name.push_str(&format!(" {commit}"));
    }
    if let Some(waiver) = &ask.waiver {
        name.push_str(&format!(
            " override {} because {}",
            waiver.gate, waiver.reason
        ));
    }
    name
}

/// What the run named `name` asks for, or `None` when it is no request.
pub(crate) fn from_run_name(name: &str) -> Option<Ask> {
    let mut words = name.strip_prefix("release ")?.splitn(2, ' ');
    let scope = Scope::parse(words.next()?)?;
    let rest = words.next().unwrap_or_default();
    let (commit, rest) = if rest.is_empty() || rest.starts_with("override ") {
        (None, rest)
    } else {
        let (commit, rest) = rest.split_once(' ').unwrap_or((rest, ""));
        (Some(commit.parse().ok()?), rest)
    };
    let waiver = if rest.is_empty() {
        None
    } else {
        let (gate, reason) = rest.strip_prefix("override ")?.split_once(" because ")?;
        let gate: Gate = gate.parse().ok()?;
        (gate.waivable() && !reason.trim().is_empty())
            .then(|| Waiver {
                gate,
                reason: reason.trim().to_owned(),
            })?
            .into()
    };
    Some(Ask {
        scope,
        commit,
        waiver,
    })
}

/// The state of the outside world, across runs.
#[derive(Debug, Default)]
pub(crate) struct Ledger {
    pub(crate) main: Vec<MainCommit>,
    /// The projects and those each depends on.
    pub(crate) projects: BTreeMap<String, Vec<String>>,
    /// `(project, index of the commit that last changed it)` with trusted
    /// records.
    pub(crate) passed: BTreeSet<(String, usize)>,
    pub(crate) deployments: Vec<Deployment>,
    /// The runs of the release workflow, oldest first.
    pub(crate) runs: Vec<Run>,
    /// Who dispatches the release workflow through the fake.
    pub(crate) dispatcher: String,
    /// The branch and what was asked of every request the fake received.
    pub(crate) dispatches: Vec<(String, Ask)>,
    /// Every apply command, as `deploy <project> <environment> <commit>`, in
    /// the order they started.
    pub(crate) applies: Vec<String>,
    /// Concurrency groups held by running jobs.
    pub(crate) groups: BTreeSet<String>,
    /// The root and the addresses of each `prepare` the fake scheduler ran.
    pub(crate) prepared: Vec<(PathBuf, Vec<String>)>,
    /// Whether every `prepare` fails.
    pub(crate) fail_prepare: bool,
    /// Releases, `environment:project`, whose apply command fails.
    pub(crate) fail_applies: BTreeSet<String>,
    /// One apply in so many fails; zero never.
    pub(crate) failure_one_in: u64,
    /// Whether apply commands and `prepare` check the release guarantees as
    /// they start.
    pub(crate) oracle: bool,
    /// Broken guarantees, in words; the simulation asserts it stays empty.
    pub(crate) violations: Vec<String>,
    rng: u64,
    /// The latest wall clock a fake saw.
    pub(crate) wall: Timestamp,
    /// How many calls the fake forge answered.
    pub(crate) github_calls: usize,
}

impl Ledger {
    /// A ledger whose main branch has one commit that changes every project
    /// of `projects`.
    pub(crate) fn new(projects: &[(&str, &[&str])], seed: u64) -> Self {
        let projects: BTreeMap<String, Vec<String>> = projects
            .iter()
            .map(|(name, depends)| {
                let depends = depends.iter().map(|name| (*name).to_owned()).collect();
                ((*name).to_owned(), depends)
            })
            .collect();
        let genesis = MainCommit {
            id: commit(MAIN_BASE),
            changes: projects.keys().map(PathBuf::from).collect(),
        };
        Self {
            main: vec![genesis],
            projects,
            dispatcher: "felipe".to_owned(),
            rng: seed ^ 0x9e37_79b9_7f4a_7c15,
            ..Self::default()
        }
    }

    /// A number from the ledger's own sequence.
    pub(crate) fn next(&mut self) -> u64 {
        self.rng = self.rng.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.rng;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^ (mixed >> 31)
    }

    fn fails(&mut self) -> bool {
        self.failure_one_in != 0 && self.next().is_multiple_of(self.failure_one_in)
    }

    /// The head of the main branch.
    pub(crate) fn head(&self) -> Commit {
        self.main.last().expect("main has a commit").id.clone()
    }

    fn index(&self, commit: &Commit) -> Option<usize> {
        self.main.iter().position(|entry| entry.id == *commit)
    }

    /// Pushes a commit that changes the folders of `projects`.
    pub(crate) fn push(&mut self, projects: &[&str]) -> Commit {
        let id = commit(MAIN_BASE + self.main.len() as u64);
        let changes = projects.iter().map(PathBuf::from).collect();
        self.main.push(MainCommit {
            id: id.clone(),
            changes,
        });
        id
    }

    /// The index of the newest commit up to `index` that changed `project`.
    fn tree(&self, project: &str, index: usize) -> usize {
        (0..=index)
            .rev()
            .find(|candidate| {
                self.main[*candidate]
                    .changes
                    .contains(&PathBuf::from(project))
            })
            .unwrap_or(0)
    }

    /// Writes trusted records for `project` at `commit`.
    pub(crate) fn pass(&mut self, project: &str, commit: &Commit) {
        let index = self.index(commit).expect("checks run on main");
        let tree = self.tree(project, index);
        self.passed.insert((project.to_owned(), tree));
    }

    /// Writes trusted records for every project at the head.
    pub(crate) fn pass_all(&mut self) {
        let head = self.head();
        let projects: Vec<String> = self.projects.keys().cloned().collect();
        for project in projects {
            self.pass(&project, &head);
        }
    }

    /// Whether `project` alone has trusted records at `commit`.
    pub(crate) fn tested_alone(&self, project: &str, commit: &Commit) -> bool {
        self.index(commit).is_some_and(|index| {
            self.passed
                .contains(&(project.to_owned(), self.tree(project, index)))
        })
    }

    /// Whether `project` and everything it depends on have trusted records at
    /// `commit`.
    pub(crate) fn tested(&self, project: &str, commit: &Commit) -> bool {
        let mut projects = vec![project.to_owned()];
        projects.extend(self.projects[project].iter().cloned());
        projects
            .iter()
            .all(|project| self.tested_alone(project, commit))
    }

    /// The deployments of `project` in `environment`, oldest first.
    fn attempts<'ledger>(
        &'ledger self,
        project: &str,
        environment: &'ledger str,
    ) -> impl DoubleEndedIterator<Item = &'ledger Deployment> {
        let task = format!("urepo:{project}");
        self.deployments.iter().filter(move |deployment| {
            deployment.environment == environment && deployment.task == task
        })
    }

    /// What the deployments say is live for `project` in `environment`: the
    /// newest deployment of that task whose newest status is a success.
    pub(crate) fn live(&self, project: &str, environment: &str) -> Option<Commit> {
        self.attempts(project, environment)
            .rev()
            .find(|deployment| deployment.state == ReleaseState::Success)
            .map(|deployment| deployment.commit.clone())
    }

    /// Whether `commit` of `project` is or was live in `environment`.
    pub(crate) fn ever_live(&self, project: &str, environment: &str, commit: &Commit) -> bool {
        self.attempts(project, environment).any(|deployment| {
            deployment.commit == *commit && deployment.state == ReleaseState::Success
        })
    }

    /// Writes a deployment for the request of run `request`, as anyone with
    /// the permission can.
    pub(crate) fn deploy(
        &mut self,
        project: &str,
        environment: &str,
        commit: &Commit,
        state: ReleaseState,
        request: Option<u64>,
    ) {
        let id = self.deployments.len() as u64 + 1;
        self.deployments.push(Deployment {
            id,
            environment: environment.to_owned(),
            task: format!("urepo:{project}"),
            commit: commit.clone(),
            state,
            created: self.wall,
            request,
        });
    }

    /// Starts a run of the release workflow named `name`, dispatched on
    /// `branch` by `actor`; returns its number.
    pub(crate) fn start_run(&mut self, name: String, actor: &str, branch: &str) -> u64 {
        let id = self.runs.len() as u64 + 1;
        self.runs.push(Run {
            id,
            name,
            actor: actor.to_owned(),
            branch: branch.to_owned(),
            event: "workflow_dispatch".to_owned(),
            created: self.wall,
            head: self.head(),
        });
        id
    }

    /// Dispatches a request for `project@environment` at `target` by
    /// `actor`, waiving *after* for `reason` when one is given, as the
    /// Actions tab would, without the checks of `urepo release request`.
    pub(crate) fn requested(
        &mut self,
        project: &str,
        environment: &str,
        target: &Commit,
        actor: &str,
        reason: Option<&str>,
    ) -> u64 {
        let name = run_name(&inputs(project, environment, Some(target), reason));
        self.start_run(name, actor, "main")
    }

    /// Dispatches a request for `scope` that names no commit, by `actor`.
    pub(crate) fn requested_default(&mut self, scope: &str, actor: &str) -> u64 {
        let ask = Ask {
            scope: Scope::parse(scope).expect("a scope"),
            commit: None,
            waiver: None,
        };
        self.start_run(run_name(&ask), actor, "main")
    }

    /// The newest request for `project@environment`, by the rules of the
    /// release workflow written independently of the core: a run of it on
    /// the main branch, dispatched, whose name asks for the project or for
    /// every project of the environment.
    pub(crate) fn newest_request(&self, project: &str, environment: &str) -> Option<(&Run, Ask)> {
        self.runs.iter().rev().find_map(|run| {
            if run.branch != "main" || run.event != "workflow_dispatch" {
                return None;
            }
            let ask = from_run_name(&run.name)?;
            let named = ask.scope.environment.as_str() == environment
                && ask
                    .scope
                    .project
                    .as_ref()
                    .is_none_or(|name| name.as_str() == project);
            named.then_some((run, ask))
        })
    }

    /// What was live for `project` in `environment` at `time`.
    fn live_at(&self, project: &str, environment: &str, time: Timestamp) -> Option<Commit> {
        self.attempts(project, environment)
            .rev()
            .find(|deployment| {
                deployment.state == ReleaseState::Success && deployment.created <= time
            })
            .map(|deployment| deployment.commit.clone())
    }

    /// The commit desired for `project` in `environment`, by the rules of
    /// the standard world, written independently of the core.
    pub(crate) fn desired(&self, project: &str, environment: &str) -> Option<Commit> {
        if environment == "prod" {
            let (run, ask) = self.newest_request(project, environment)?;
            let Some(named) = ask.commit else {
                return self.live_at(project, "staging", run.created);
            };
            return self
                .main
                .iter()
                .find(|entry| entry.id.as_str().starts_with(named.as_str()))
                .map(|entry| entry.id.clone());
        }
        let mut folders = vec![PathBuf::from(project)];
        folders.extend(self.projects[project].iter().map(PathBuf::from));
        let live = self.live(project, environment);
        for entry in self.main.iter().rev() {
            if !entry.changes.iter().any(|path| folders.contains(path)) {
                continue;
            }
            if live.as_ref() == Some(&entry.id) || self.tested(project, &entry.id) {
                return Some(entry.id.clone());
            }
        }
        None
    }

    /// Checks the release guarantees as an apply command starts, `token`
    /// saying whether it sees a GitHub token.
    fn on_apply(&mut self, project: &str, environment: &str, target: &Commit, token: bool) {
        self.applies
            .push(format!("deploy {project} {environment} {target}"));
        if !self.oracle {
            return;
        }
        let name = format!("{project}@{environment}");
        let group = format!("urepo-{environment}-{project}");
        let mut broken = Vec::new();
        if !self.groups.contains(&group) {
            broken.push(format!("no overlap: {name} applied outside {group}"));
        }
        if !self.tested(project, target) {
            broken.push(format!("only tested commits: {target} applied to {name}"));
        }
        if self.desired(project, environment).as_ref() != Some(target) {
            broken.push(format!(
                "only desired commits: {target} applied to {name}, which nothing asks for"
            ));
        }
        if self.live(project, environment).as_ref() == Some(target) {
            broken.push(format!("no replay: {target} applied again to {name}"));
        }
        let request = match environment {
            "prod" => self.newest_request(project, environment),
            _ => None,
        };
        let failed = self
            .attempts(project, environment)
            .rev()
            .find(|deployment| deployment.commit == *target)
            .is_some_and(|newest| {
                newest.state == ReleaseState::Failure
                    && newest.request == request.as_ref().map(|(run, _)| run.id)
            });
        if failed {
            broken.push(format!(
                "no retry: {target} applied to {name} again after its last attempt failed"
            ));
        }
        if environment == "prod" {
            let waived = request.is_some_and(|(_, ask)| ask.waiver.is_some());
            if !waived && !self.ever_live(project, "staging", target) {
                broken.push(format!(
                    "after: {target} applied to {name} while never live in staging"
                ));
            }
        }
        if token {
            broken.push(format!(
                "no token: the apply command of {name} sees a GitHub token"
            ));
        }
        self.violations.extend(broken);
    }
}

/// What a request for `project@environment` at `target` asks, waiving
/// *after* for `reason` when one is given.
pub(crate) fn inputs(
    project: &str,
    environment: &str,
    target: Option<&Commit>,
    reason: Option<&str>,
) -> Ask {
    Ask {
        scope: Scope::parse(&format!("{project}@{environment}")).expect("a scope"),
        commit: target.cloned(),
        waiver: reason.map(|reason| Waiver {
            gate: Gate::After,
            reason: reason.to_owned(),
        }),
    }
}

/// The shared ledger.
pub(crate) type Shared = Arc<Mutex<Ledger>>;

fn lock(shared: &Shared) -> MutexGuard<'_, Ledger> {
    shared
        .lock()
        .expect("no fake panics while it holds the ledger")
}

/// Waits a millisecond, so the call is a step the simulator can reorder or
/// kill at, and notes the wall clock.
async fn pause(sys: &dyn Sys, shared: &Shared) {
    sys.sleep(Duration::from_millis(1)).await;
    let wall = sys.wall();
    lock(shared).wall = wall;
}

/// The forge, faked over the ledger, for one job or for no job. The core's
/// tests cannot reach the real client, which lives in `urepo-ext`, so the
/// forge is faked here at the trait; the suite of `urepo-ext` models GitHub
/// over HTTP for the client's own tests.
pub(crate) struct FakeForge {
    shared: Shared,
    /// The release of the job, the only one it may record.
    job: Option<ReleaseAddress>,
}

impl FakeForge {
    /// Waits as every fake call does, and counts the call.
    async fn answer(&self, sys: &dyn Sys) {
        pause(sys, &self.shared).await;
        lock(&self.shared).github_calls += 1;
    }
}

impl Forge for FakeForge {
    fn credentials(&self) -> &'static [&'static str] {
        &TOKEN_VARIABLES
    }

    fn live_commit<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
    ) -> Answer<'call, Option<Commit>> {
        Box::pin(async move {
            self.answer(sys).await;
            Ok(lock(&self.shared).live(project.as_str(), environment.as_str()))
        })
    }

    fn releases<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: Option<&'call Commit>,
    ) -> Answer<'call, Vec<PastRelease>> {
        Box::pin(async move {
            self.answer(sys).await;
            let ledger = lock(&self.shared);
            Ok(ledger
                .attempts(project.as_str(), environment.as_str())
                .rev()
                .filter(|deployment| commit.is_none_or(|commit| deployment.commit == *commit))
                .map(|deployment| PastRelease {
                    id: deployment.id,
                    commit: deployment.commit.clone(),
                    created: deployment.created,
                    state: Some(deployment.state),
                    request: deployment.request,
                })
                .collect())
        })
    }

    fn record_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call EnvironmentName,
        project: &'call ProjectName,
        commit: &'call Commit,
        request: Option<u64>,
        state: ReleaseState,
    ) -> Answer<'call, ()> {
        Box::pin(async move {
            self.answer(sys).await;
            let mut ledger = lock(&self.shared);
            let address = format!("{project}@{environment}");
            if self.job.as_ref().map(ToString::to_string) != Some(address.clone()) {
                ledger
                    .violations
                    .push(format!("independence: {address} recorded outside its job"));
            }
            ledger.deploy(
                project.as_str(),
                environment.as_str(),
                commit,
                state,
                request,
            );
            Ok(())
        })
    }

    fn branch_head<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
    ) -> Answer<'call, Commit> {
        Box::pin(async move {
            self.answer(sys).await;
            assert_eq!(branch, "main", "releases read the main branch");
            Ok(lock(&self.shared).head())
        })
    }

    fn newest_request<'call>(
        &'call self,
        sys: &'call dyn Sys,
        address: &'call ReleaseAddress,
        branch: &'call str,
    ) -> Answer<'call, Option<Request>> {
        Box::pin(async move {
            self.answer(sys).await;
            let ledger = lock(&self.shared);
            Ok(ledger.runs.iter().rev().find_map(|run| {
                let counts = run.branch == branch && run.event == "workflow_dispatch";
                let ask = from_run_name(&run.name).filter(|_| counts)?;
                ask.scope.covers(address).then(|| Request {
                    ask,
                    actor: run.actor.clone(),
                    id: run.id,
                    created: run.created,
                    head: run.head.clone(),
                })
            }))
        })
    }

    fn request<'call>(
        &'call self,
        sys: &'call dyn Sys,
        branch: &'call str,
        ask: &'call Ask,
        dry_run: DryRun,
    ) -> Answer<'call, String> {
        Box::pin(async move {
            self.answer(sys).await;
            if dry_run == DryRun::Off {
                let mut ledger = lock(&self.shared);
                ledger.dispatches.push((branch.to_owned(), ask.clone()));
                let actor = ledger.dispatcher.clone();
                ledger.start_run(run_name(ask), &actor, branch);
            }
            Ok(run_name(ask))
        })
    }
}

/// The history of the main branch, faked over the ledger.
pub(crate) struct FakeHistory {
    shared: Shared,
}

impl History for FakeHistory {
    fn commits<'call>(
        &'call self,
        sys: &'call dyn Sys,
        from: Option<&'call Commit>,
        to: &'call Commit,
        paths: &'call [PathBuf],
    ) -> Answer<'call, Vec<Commit>> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            let ledger = lock(&self.shared);
            let Some(end) = ledger.index(to) else {
                return Err(ReleaseError::History {
                    reason: format!("no commit {to}"),
                });
            };
            let start = from
                .and_then(|from| ledger.index(from))
                .map_or(0, |index| index + 1);
            let changes = |entry: &MainCommit| {
                entry.changes.iter().any(|changed| {
                    paths
                        .iter()
                        .any(|path| path.as_os_str().is_empty() || changed.starts_with(path))
                })
            };
            Ok(ledger
                .main
                .get(start..=end)
                .unwrap_or_default()
                .iter()
                .rev()
                .filter(|entry| changes(entry))
                .map(|entry| entry.id.clone())
                .collect())
        })
    }

    fn on_branch<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        branch: &'call str,
    ) -> Answer<'call, Option<Commit>> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            assert_eq!(branch, "main", "releases read the main branch");
            Ok(lock(&self.shared)
                .main
                .iter()
                .find(|entry| entry.id.as_str().starts_with(commit.as_str()))
                .map(|entry| entry.id.clone()))
        })
    }

    /// The simulated workspace is checked out at every commit it releases.
    fn checkout<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        _commit: &'call Commit,
    ) -> Answer<'call, Option<PathBuf>> {
        Box::pin(async { Ok(None) })
    }

    fn close<'call>(&'call self, _sys: &'call dyn Sys, root: &'call Path) -> Answer<'call, ()> {
        Box::pin(
            async move { panic!("no tree was checked out, yet {} was closed", root.display()) },
        )
    }
}

/// The trusted records, faked over the ledger.
pub(crate) struct FakeTrusted {
    shared: Shared,
}

impl Trusted for FakeTrusted {
    fn tested<'call>(
        &'call self,
        sys: &'call dyn Sys,
        project: &'call ProjectName,
        commit: &'call Commit,
    ) -> Answer<'call, bool> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            Ok(lock(&self.shared).tested_alone(project.as_str(), commit))
        })
    }
}

/// The scheduler, faked: it runs nothing, notes each `prepare` with its
/// root and whether it sees a GitHub token, and fails it when the ledger
/// says.
pub(crate) struct FakeTasks {
    shared: Shared,
}

impl TaskRunner for FakeTasks {
    fn run<'call>(
        &'call self,
        sys: &'call dyn Sys,
        root: &'call Path,
        tasks: &'call [TaskAddress],
    ) -> BoxFuture<'call, Result<TasksOutcome, Error>> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            let token = TOKEN_VARIABLES
                .iter()
                .any(|name| sys.variable(name).is_some());
            let mut ledger = lock(&self.shared);
            if token {
                ledger
                    .violations
                    .push("no token: a task of `prepare` sees a GitHub token".to_owned());
            }
            ledger.prepared.push((
                root.to_path_buf(),
                tasks.iter().map(ToString::to_string).collect(),
            ));
            Ok(if ledger.fail_prepare {
                TasksOutcome::Failed {
                    output: "build failed".to_owned(),
                }
            } else {
                TasksOutcome::Succeeded
            })
        })
    }
}

/// The four fakes of one job.
pub(crate) struct Fakes {
    forge: FakeForge,
    history: FakeHistory,
    trusted: FakeTrusted,
    tasks: FakeTasks,
}

impl Fakes {
    /// The capabilities the gates read.
    pub(crate) fn capabilities(&self) -> Capabilities<'_> {
        Capabilities {
            forge: &self.forge,
            history: &self.history,
            trusted: &self.trusted,
        }
    }
}

/// Releases a job's concurrency group when the job ends, killed or not, as
/// GitHub does.
struct GroupGuard {
    shared: Shared,
    group: String,
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Ok(mut ledger) = self.shared.lock() {
            ledger.groups.remove(&self.group);
        }
    }
}

/// A workspace, its graph, its extensions, and its outside world.
pub(crate) struct Lab {
    pub(crate) files: Vec<(String, String)>,
    pub(crate) graph: Graph,
    pub(crate) extensions: Vec<FakeExtension>,
    pub(crate) shared: Shared,
}

impl Lab {
    /// A lab over `files` with `graph`, whose ledger knows `projects`.
    pub(crate) fn with_graph(
        files: Vec<(String, String)>,
        graph: Graph,
        projects: &[(&str, &[&str])],
        seed: u64,
    ) -> Self {
        Self {
            files,
            graph,
            extensions: Vec::new(),
            shared: Arc::new(Mutex::new(Ledger::new(projects, seed))),
        }
    }

    /// A lab over `files`, loading their graph.
    pub(crate) fn custom(files: Vec<(String, String)>, projects: &[(&str, &[&str])]) -> Self {
        let graph = load_graph(&files);
        Self::with_graph(files, graph, projects, 0)
    }

    /// The standard world of three projects.
    pub(crate) fn standard(seed: u64) -> Self {
        Self::standard_with(load_graph(&standard_files()), seed)
    }

    /// The standard world with its graph already loaded.
    pub(crate) fn standard_with(graph: Graph, seed: u64) -> Self {
        Self::with_graph(
            standard_files(),
            graph,
            &[("a", &[]), ("b", &["a"]), ("c", &[])],
            seed,
        )
    }

    /// The ledger.
    pub(crate) fn ledger(&self) -> MutexGuard<'_, Ledger> {
        lock(&self.shared)
    }

    /// Writes the files into `world` and teaches it the `deploy` command,
    /// which fails as often as the ledger says, and the `plan` command, which
    /// prints its arguments.
    pub(crate) fn install(&self, world: &mut World) {
        for (path, text) in &self.files {
            world.files_mut().write(path, text.as_bytes());
        }
        let shared = Arc::clone(&self.shared);
        world.process(move |invocation| {
            let script = invocation.script()?;
            if let Some(arguments) = script.strip_prefix("plan ") {
                return Some(Behaviour::exit(0).stdout(format!("would deploy {arguments}\n")));
            }
            let mut words = script.split(' ');
            if words.next() != Some("deploy") {
                return None;
            }
            let parts: Vec<&str> = words.collect();
            let [project, environment, target] = parts[..] else {
                return None;
            };
            let target: Commit = target.parse().ok()?;
            let token = TOKEN_VARIABLES
                .iter()
                .any(|name| invocation.variable(name).is_some());
            let mut ledger = lock(&shared);
            ledger.on_apply(project, environment, &target, token);
            let name = format!("{environment}:{project}");
            let status = i32::from(ledger.fail_applies.contains(&name) || ledger.fails());
            Some(Behaviour::exit(status).lasting(Duration::from_millis(5)))
        });
    }

    /// The fakes of the job of `job`, or of no job.
    pub(crate) fn fakes(&self, job: Option<&ReleaseAddress>) -> Fakes {
        Fakes {
            forge: FakeForge {
                shared: Arc::clone(&self.shared),
                job: job.cloned(),
            },
            history: FakeHistory {
                shared: Arc::clone(&self.shared),
            },
            trusted: FakeTrusted {
                shared: Arc::clone(&self.shared),
            },
            tasks: FakeTasks {
                shared: Arc::clone(&self.shared),
            },
        }
    }

    /// Runs `urepo ci apply` for `address` alone, as a job that already holds
    /// its group.
    pub(crate) fn apply(
        &self,
        world: &mut World,
        address: &str,
        dry_run: DryRun,
    ) -> Outcome<Result<CiApplyView, Error>> {
        let address: ReleaseAddress = address.parse().expect("a release address");
        match self.round_with(world, &[address], dry_run) {
            Outcome::Finished(mut views) => Outcome::Finished(views.pop().expect("one job ran")),
            Outcome::Killed => Outcome::Killed,
        }
    }

    /// Runs one `urepo ci apply` job per address at once, each entering its
    /// concurrency group first and queueing while another job holds it.
    pub(crate) fn round(
        &self,
        world: &mut World,
        addresses: &[ReleaseAddress],
    ) -> Outcome<Vec<Result<CiApplyView, Error>>> {
        self.round_with(world, addresses, DryRun::Off)
    }

    fn round_with(
        &self,
        world: &mut World,
        addresses: &[ReleaseAddress],
        dry_run: DryRun,
    ) -> Outcome<Vec<Result<CiApplyView, Error>>> {
        let jobs: Vec<(Fakes, &ReleaseAddress)> = addresses
            .iter()
            .map(|address| (self.fakes(Some(address)), address))
            .collect();
        world.run(async |sys| {
            let runs = jobs.iter().map(|(fakes, address)| async move {
                let group = format!("urepo-{}-{}", address.environment, address.project);
                while !lock(&self.shared).groups.insert(group.clone()) {
                    sys.sleep(Duration::from_millis(3)).await;
                }
                let _guard = GroupGuard {
                    shared: Arc::clone(&self.shared),
                    group,
                };
                let session = self.session(sys);
                release::ci_apply(
                    &session,
                    fakes.capabilities(),
                    &fakes.tasks,
                    address,
                    dry_run,
                )
                .await
            });
            future::join_all(runs).await
        })
    }

    /// Runs `urepo ci apply --list`.
    pub(crate) fn list(&self, world: &mut World) -> Outcome<Result<CiApplyListView, Error>> {
        let fakes = self.fakes(None);
        world.run(async |sys| {
            release::ci_apply_list(&self.session(sys), fakes.capabilities(), None).await
        })
    }

    /// Runs `urepo ci apply --list --request <scope>`, as the job that the
    /// request for `scope` started.
    pub(crate) fn list_for(
        &self,
        world: &mut World,
        scope: &str,
    ) -> Outcome<Result<CiApplyListView, Error>> {
        let fakes = self.fakes(None);
        let scope = Scope::parse(scope).expect("a scope");
        world.run(async |sys| {
            release::ci_apply_list(&self.session(sys), fakes.capabilities(), Some(&scope)).await
        })
    }

    /// Runs `urepo release request` for `project@prod` at `target` as
    /// `actor`, waiving *after* for `reason` when one is given.
    pub(crate) fn request(
        &self,
        world: &mut World,
        project: &str,
        target: Option<&Commit>,
        reason: Option<&str>,
        actor: &str,
    ) -> Outcome<Result<release::ReleaseRequestView, Error>> {
        self.ledger().dispatcher = actor.to_owned();
        let scope = Scope::parse(&format!("{project}@prod")).expect("a scope");
        let waiver = reason.map(|reason| Waiver {
            gate: Gate::After,
            reason: reason.to_owned(),
        });
        let fakes = self.fakes(None);
        world.run(async |sys| {
            release::request(
                &self.session(sys),
                fakes.capabilities(),
                &scope,
                target,
                waiver,
                DryRun::Off,
            )
            .await
        })
    }

    /// `urepo release plan` of `address`, as a call.
    pub(crate) fn plan(
        &self,
        world: &mut World,
        address: &ReleaseAddress,
        commit: Option<&Commit>,
    ) -> Result<ReleasePlanView, Error> {
        let fakes = self.fakes(None);
        world
            .run(async |sys| {
                release::plan(
                    &self.session(sys),
                    fakes.capabilities(),
                    &fakes.tasks,
                    address,
                    commit,
                )
                .await
            })
            .finished()
            .expect("a call without faults finishes")
    }

    /// A session over the lab's graph and extensions on the simulated
    /// machine of `sys`.
    pub(crate) fn session<'call>(&self, sys: &'call dyn Sys) -> Session<'call> {
        let extensions = self
            .extensions
            .iter()
            .cloned()
            .map(FakeExtension::boxed)
            .collect();
        Session::resolved(
            sys,
            self.graph.clone(),
            Registry::new(extensions),
            session::outside(),
        )
    }

    /// Runs any core function with the fakes of no job.
    pub(crate) fn call<T>(
        &self,
        world: &mut World,
        program: impl AsyncFnOnce(&Session<'_>, Capabilities<'_>) -> T,
    ) -> T {
        let fakes = self.fakes(None);
        world
            .run(async |sys| program(&self.session(sys), fakes.capabilities()).await)
            .finished()
            .expect("a call without faults finishes")
    }
}

/// Loads the graph of `files` in a world of its own.
pub(crate) fn load_graph(files: &[(String, String)]) -> Graph {
    let mut world = World::new(0);
    for (path, text) in files {
        world.files_mut().write(path, text.as_bytes());
    }
    let registry = Registry::new(Vec::new());
    let loaded = world.run(async |sys| {
        let configuration = Configuration::load(sys, Path::new(ROOT), &[])?;
        Graph::load(sys, &configuration, &registry).await
    });
    loaded
        .finished()
        .expect("loading runs without faults")
        .expect("the fixture's graph loads")
}
