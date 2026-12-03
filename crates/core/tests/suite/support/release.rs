//! The outside world of a release, faked: GitHub, the repository's history,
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
    Commit, DryRun, Gate, ImageName, ProjectName, ReleaseAddress, TaskAddress,
};
use urepo_core::release::{
    ACTIONS_ACCOUNT, Action, Answer, Capabilities, CiApplyListView, CiApplyView, CiRequestView,
    DeploymentId, DeploymentRecord, DeploymentState, GitHub, History, Record, ReleaseError,
    ReleaseInputs, ReleaseRecord, ReleaseRequest, ReleaseRun, TaskRunner, TasksOutcome, Trusted,
    run_name,
};
use urepo_core::session::Session;
use urepo_core::store::StoreError;
use urepo_core::{Error, release};
use urepo_sys::sim::{Behaviour, Outcome, World};
use urepo_sys::{BoxFuture, Sys, Timestamp};

use super::session;
use super::world::ROOT;

/// The identifier of the first release record, apart from the deployment
/// records the reconciler writes.
const RECORD_BASE: u64 = 1_000_000;

/// The root file of the standard world: `staging` is automatic, `prod`
/// follows it after a soak of an hour, with one approval from `alice` or the
/// team `org/owners`, inside a window from 20:00 to 12:00 the next day in
/// New York.
pub(crate) const ROOT_FILE: &str = r#"[workspace]
name    = "sim"
urepo = "0.1.0"

[environment.staging]
source = "main"
auto   = true

[environment.prod]
after     = "staging"
soak      = "1h"
approvals = 1
approvers = ["alice", "org/owners"]
window    = { days = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"], from = "20:00", to = "12:00", zone = "America/New_York" }

[contract.api]
paths = ["contract/**"]
binds = ["a", "c"]
check = "a:compat"
"#;

/// The project file of `name` in the standard world, with `depends`.
pub(crate) fn project_file(name: &str, depends: &[&str]) -> String {
    let depends: Vec<String> = depends.iter().map(|name| format!("\"{name}\"")).collect();
    format!(
        r#"[project]
name    = "{name}"
depends = [{depends}]

[task.pause]
run = "pause {name}"

[task.resume]
run = "resume {name}"

[task.compat]
run = "compat {name}"

[release.staging]
apply     = "deploy {{project}} {{environment}} {{instance}} {{commit}}"
instances = ["east", "west"]

[release.prod]
apply     = "deploy {{project}} {{environment}} {{instance}} {{commit}}"
instances = ["east", "west"]
rollout   = [["east"], ["*"]]
before    = ["pause"]
finally   = ["resume"]
"#,
        depends = depends.join(", ")
    )
}

/// The standard world: three projects, `b` depending on `a`, in `staging`
/// and `prod`, with two instances each.
pub(crate) fn standard_files() -> Vec<(String, String)> {
    vec![
        (format!("{ROOT}/.urepo/urepo.toml"), ROOT_FILE.to_owned()),
        (format!("{ROOT}/a/urepo.toml"), project_file("a", &[])),
        (format!("{ROOT}/b/urepo.toml"), project_file("b", &["a"])),
        (format!("{ROOT}/c/urepo.toml"), project_file("c", &[])),
    ]
}

/// A commit with a recognisable number.
pub(crate) fn commit(number: u64) -> Commit {
    format!("{number:08x}")
        .parse()
        .expect("eight hex digits are a commit")
}

/// The one file of the contract `api` in the standard world.
pub(crate) const CONTRACT_FILE: &str = "contract/api.proto";

/// The first commit of the main branch.
const MAIN_BASE: u64 = 0x1000_0000;

/// A commit of the main branch.
#[derive(Clone, Debug)]
pub(crate) struct MainCommit {
    pub(crate) id: Commit,
    /// Every path it changes: project folders and contract files.
    pub(crate) changes: Vec<PathBuf>,
}

/// What the fake scheduler saw of one job.
#[derive(Clone, Debug, Default)]
pub(crate) struct JobLog {
    pub(crate) group: String,
    /// The release the job applies, `project@environment`, empty for no job.
    pub(crate) address: String,
    /// The name and commit of each deployment record the job created.
    pub(crate) created: Vec<(String, Commit)>,
    pub(crate) task_runs: u32,
    pub(crate) before_ran: bool,
    pub(crate) finally_ran: bool,
}

/// The state of the outside world, across runs.
#[derive(Debug, Default)]
pub(crate) struct Ledger {
    pub(crate) main: Vec<MainCommit>,
    /// Files that never change on the main branch: the configuration.
    pub(crate) constant: BTreeMap<PathBuf, String>,
    /// Files that change on the main branch, contract files, by path: each
    /// version and the index of the main commit that wrote it.
    pub(crate) files: BTreeMap<PathBuf, Vec<(usize, String)>>,
    /// The projects and those each depends on.
    pub(crate) projects: BTreeMap<String, Vec<String>>,
    /// `(project, index of the commit that last changed it)` with trusted
    /// records.
    pub(crate) passed: BTreeSet<(String, usize)>,
    pub(crate) images: BTreeMap<(String, String, Commit), String>,
    pub(crate) records: Vec<DeploymentRecord>,
    /// The runs of the release workflow.
    pub(crate) runs: Vec<ReleaseRun>,
    /// Every release record, with the environment name it is under.
    pub(crate) release_records: Vec<(String, ReleaseRecord)>,
    pub(crate) teams: BTreeMap<String, Vec<String>>,
    pub(crate) dispatches: Vec<ReleaseInputs>,
    /// `(environment:project, commit)` with the time the commit first was
    /// live on every instance there, by the records.
    pub(crate) was_live: BTreeMap<(String, Commit), Timestamp>,
    /// What the apply command last set on each instance, by record name.
    pub(crate) platform: BTreeMap<String, Commit>,
    /// Every apply command, as `deploy <project> <environment> <instance>
    /// <commit>`, in the order they started.
    pub(crate) applies: Vec<String>,
    /// Each `environment:project` a running job has written records of, and
    /// that job, which no other job may release until it ends.
    pub(crate) owners: BTreeMap<String, usize>,
    /// Concurrency groups held by running jobs.
    pub(crate) groups: BTreeSet<String>,
    /// Groups whose job has run `before` and not yet `finally`.
    pub(crate) bracket_open: BTreeSet<String>,
    pub(crate) jobs: Vec<JobLog>,
    /// The addresses of each call of the fake scheduler, in order.
    pub(crate) ran_tasks: Vec<Vec<String>>,
    /// The root and the addresses of each `prepare` the fake scheduler ran,
    /// in order.
    pub(crate) prepared: Vec<(PathBuf, Vec<String>)>,
    /// Whether every `prepare` fails.
    pub(crate) fail_prepare: bool,
    /// The release variables each call of the fake scheduler saw, as
    /// `project environment commit 'from'`.
    pub(crate) contexts: Vec<String>,
    /// Broken guarantees, in words; the simulation asserts it stays empty.
    pub(crate) violations: Vec<String>,
    /// The projects the contract `api` binds, whose concurrency group is
    /// shared.
    pub(crate) bound: Vec<String>,
    /// `(check task, commit, peer commit)` with a trusted record of the
    /// check run with `UREPO_PEER_COMMIT` set to the peer.
    pub(crate) compatible: BTreeSet<(String, Commit, Commit)>,
    /// Whether apply commands check the guarantees of Table 4 as they start.
    pub(crate) oracle: bool,
    /// One apply, and one `before`, in so many fails; zero never.
    pub(crate) failure_one_in: u64,
    /// Record names whose apply command fails.
    pub(crate) fail_applies: BTreeSet<String>,
    /// Whether every `before` fails.
    pub(crate) fail_before: bool,
    /// Whether every `before` cannot run at all, as when the store does not
    /// answer.
    pub(crate) before_unreachable: bool,
    rng: u64,
    /// The latest wall clock a fake saw.
    pub(crate) wall: Timestamp,
    /// How many calls the fake GitHub answered.
    pub(crate) github_calls: usize,
}

impl Ledger {
    /// A ledger whose main branch has one commit that changes every project,
    /// with the configuration of `files` and the projects of `projects`.
    pub(crate) fn new(files: &[(String, String)], projects: &[(&str, &[&str])], seed: u64) -> Self {
        let constant = files
            .iter()
            .map(|(path, text)| {
                let relative = Path::new(path)
                    .strip_prefix(ROOT)
                    .expect("fixtures are under the root");
                (relative.to_path_buf(), text.clone())
            })
            .collect();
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
        let mut files = BTreeMap::new();
        files.insert(PathBuf::from(CONTRACT_FILE), vec![(0, "v0\n".to_owned())]);
        Self {
            main: vec![genesis],
            constant,
            files,
            projects,
            rng: seed ^ 0x9e37_79b9_7f4a_7c15,
            ..Self::default()
        }
    }

    /// A ledger whose main branch is `trees`, oldest first, each commit with
    /// its whole tree as files relative to the root.
    pub(crate) fn of_trees(trees: &[(Commit, Vec<(String, String)>)]) -> Self {
        let mut ledger = Self::default();
        for (index, (id, files)) in trees.iter().enumerate() {
            ledger.main.push(MainCommit {
                id: id.clone(),
                changes: Vec::new(),
            });
            for (path, text) in files {
                ledger
                    .files
                    .entry(PathBuf::from(path))
                    .or_default()
                    .push((index, text.clone()));
            }
        }
        ledger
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

    /// Pushes a commit that changes the contract file, and the folders of
    /// `projects`.
    pub(crate) fn push_contract(&mut self, projects: &[&str]) -> Commit {
        let id = self.push(projects);
        let index = self.main.len() - 1;
        self.main[index].changes.push(PathBuf::from("contract"));
        self.files
            .entry(PathBuf::from(CONTRACT_FILE))
            .or_default()
            .push((index, format!("v{index}\n")));
        id
    }

    /// The text of the contract file at `commit`.
    pub(crate) fn contract_at(&self, commit: &Commit) -> Option<String> {
        let index = self.index(commit)?;
        self.files[Path::new(CONTRACT_FILE)]
            .iter()
            .rev()
            .find(|(written, _)| *written <= index)
            .map(|(_, text)| text.clone())
    }

    /// The concurrency group of `project` in `environment`, by the rule the
    /// core states: projects bound by a contract share one.
    pub(crate) fn group(&self, project: &str, environment: &str) -> String {
        if self.bound.iter().any(|bound| bound == project) {
            format!("urepo-{environment}-{}", self.bound.join("+"))
        } else {
            format!("urepo-{environment}-{project}")
        }
    }

    /// Checks *agreement* in its weakened form (`docs/model/README.md`): on
    /// each instance where the latest records of both bound projects are
    /// successes, their live commits have one contract file or a check
    /// declared them compatible.
    pub(crate) fn check_agreement(&mut self) {
        if self.bound.len() < 2 {
            return;
        }
        let mut broken = Vec::new();
        for environment in ["staging", "prod"] {
            for instance in ["east", "west"] {
                let sides: Vec<Option<Commit>> = self
                    .bound
                    .iter()
                    .map(|project| {
                        let name = format!("{environment}:{project}:{instance}");
                        let latest = self
                            .records
                            .iter()
                            .filter(|record| record.environment == name)
                            .max_by_key(|record| record.id)?;
                        (latest.state == DeploymentState::Success).then(|| latest.commit.clone())
                    })
                    .collect();
                let [Some(first), Some(second)] = &sides[..] else {
                    continue;
                };
                let agree = self.contract_at(first) == self.contract_at(second)
                    || self.compatible.iter().any(|(_, commit, peer)| {
                        (commit == first && peer == second) || (commit == second && peer == first)
                    });
                if !agree {
                    broken.push(format!(
                        "agreement: {environment}:{instance} runs {} at {first} and {} at {second} on different contract files",
                        self.bound[0], self.bound[1]
                    ));
                }
            }
        }
        self.violations.extend(broken);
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

    /// What the records say is live under `name`, and since when.
    pub(crate) fn live(&self, name: &str) -> Option<(Commit, Timestamp)> {
        self.records
            .iter()
            .filter(|record| record.environment == name && record.state == DeploymentState::Success)
            .max_by_key(|record| record.id)
            .map(|record| (record.commit.clone(), record.updated))
    }

    /// Notes when a commit became live on both instances of the
    /// `environment:project` that the record name `name` belongs to.
    fn note_live(&mut self, name: &str, wall: Timestamp) {
        let Some((prefix, _)) = name.rsplit_once(':') else {
            return;
        };
        let lives: Vec<Option<Commit>> = ["east", "west"]
            .iter()
            .map(|instance| {
                self.live(&format!("{prefix}:{instance}"))
                    .map(|(commit, _)| commit)
            })
            .collect();
        if let Some(Some(first)) = lives.first()
            && lives.iter().all(|live| live.as_ref() == Some(first))
        {
            self.was_live
                .entry((prefix.to_owned(), first.clone()))
                .or_insert(wall);
        }
    }

    /// Starts a run of the release workflow, dispatched on `branch` by
    /// `actor`, named as the release workflow names it; returns its number.
    pub(crate) fn dispatch(&mut self, inputs: &ReleaseInputs, actor: &str, branch: &str) -> u64 {
        let id = self.runs.len() as u64 + 1;
        self.runs.push(ReleaseRun {
            id,
            branch: branch.to_owned(),
            event: "workflow_dispatch".to_owned(),
            actor: actor.to_owned(),
            name: run_name(
                inputs.action,
                &inputs.project,
                &inputs.environment,
                &inputs.commit,
                &inputs.with,
                &inputs.overrides,
            ),
            created: self.wall,
            updated: self.wall,
            completed: false,
        });
        id
    }

    /// Writes `record` under `environment` as `creator`, as GitHub would
    /// for any token, at the ledger's wall clock.
    pub(crate) fn write_record(&mut self, environment: &str, record: Record, creator: &str) {
        let id = DeploymentId(RECORD_BASE + self.release_records.len() as u64);
        self.release_records.push((
            environment.to_owned(),
            ReleaseRecord {
                id,
                creator: creator.to_owned(),
                created: self.wall,
                record: Some(record),
            },
        ));
    }

    /// Records a request for `project@environment` at `target` by `actor`,
    /// waiving `waived`, as a dispatch of the release workflow would, without
    /// its checks.
    pub(crate) fn recorded(
        &mut self,
        project: &str,
        environment: &str,
        target: &Commit,
        actor: &str,
        waived: &[Gate],
    ) -> u64 {
        let inputs = inputs(Action::Request, project, environment, target, &[], waived);
        let run = self.dispatch(&inputs, actor, "main");
        let record = record_of(&inputs, project, actor, run, None);
        self.write_record(&format!("{environment}:{project}"), record, ACTIONS_ACCOUNT);
        run
    }

    /// Records `approver`'s approval of the newest request for
    /// `project@environment`, as a dispatch would, without its checks.
    pub(crate) fn approved(&mut self, project: &str, environment: &str, approver: &str) {
        let (request, target, _) = self
            .newest_request(project, environment)
            .expect("a request to approve");
        let inputs = inputs(Action::Approve, project, environment, &target, &[], &[]);
        let run = self.dispatch(&inputs, approver, "main");
        let record = record_of(&inputs, project, approver, run, Some(request));
        self.write_record(&format!("{environment}:{project}"), record, ACTIONS_ACCOUNT);
    }

    /// The newest request for `project@environment` that the fake wrote,
    /// as `(run, commit, waived gates)`.
    pub(crate) fn newest_request(
        &self,
        project: &str,
        environment: &str,
    ) -> Option<(u64, Commit, Vec<Gate>)> {
        let name = format!("{environment}:{project}");
        self.release_records
            .iter()
            .filter(|(under, found)| *under == name && found.creator == ACTIONS_ACCOUNT)
            .filter_map(|(_, found)| found.record.as_ref())
            .filter(|record| record.action == Action::Request)
            .filter(|record| {
                self.runs.iter().any(|run| {
                    run.id == record.run && run.branch == "main" && record.named_by(&run.name)
                })
            })
            .max_by_key(|record| {
                let run = &self.runs[usize::try_from(record.run - 1).expect("a small run")];
                (run.created, run.id)
            })
            .map(|record| (record.run, record.commit.clone(), record.overrides.clone()))
    }

    /// The accounts whose approvals of run `request` of `project@prod` the
    /// fake wrote, by runs on the main branch.
    fn approvers_of(&self, project: &str, request: u64) -> Vec<String> {
        let name = format!("prod:{project}");
        self.release_records
            .iter()
            .filter(|(under, found)| *under == name && found.creator == ACTIONS_ACCOUNT)
            .filter_map(|(_, found)| found.record.as_ref())
            .filter(|record| record.action == Action::Approve && record.request == Some(request))
            .filter(|record| {
                self.runs.iter().any(|run| {
                    run.id == record.run && run.branch == "main" && record.named_by(&run.name)
                })
            })
            .map(|record| record.actor.clone())
            .collect()
    }

    /// The commit the main branch asks for in `environment`, by the rules of
    /// the standard world, written independently of the core.
    pub(crate) fn desired(&self, project: &str, environment: &str) -> Option<Commit> {
        if environment == "prod" {
            return self
                .newest_request(project, environment)
                .map(|(_, commit, _)| commit);
        }
        let mut folders = vec![PathBuf::from(project)];
        folders.extend(self.projects[project].iter().map(PathBuf::from));
        if self.bound.iter().any(|bound| bound == project) {
            folders.push(PathBuf::from("contract"));
        }
        let lives: Vec<Option<Commit>> = ["east", "west"]
            .iter()
            .map(|instance| {
                self.live(&format!("{environment}:{project}:{instance}"))
                    .map(|(commit, _)| commit)
            })
            .collect();
        for entry in self.main.iter().rev() {
            if !entry.changes.iter().any(|path| folders.contains(path)) {
                continue;
            }
            let everywhere = lives.iter().all(|live| live.as_ref() == Some(&entry.id));
            if everywhere || self.tested(project, &entry.id) {
                return Some(entry.id.clone());
            }
        }
        None
    }

    /// Checks the guarantees of Table 4 as an apply command starts, and
    /// records what the platform now runs.
    fn on_apply(&mut self, project: &str, environment: &str, instance: &str, target: &Commit) {
        let name = format!("{environment}:{project}:{instance}");
        let group = self.group(project, environment);
        self.applies.push(format!(
            "deploy {project} {environment} {instance} {target}"
        ));
        if self.oracle {
            self.check_apply(project, environment, &name, &group, target);
        }
        self.platform.insert(name, target.clone());
    }

    fn check_apply(
        &mut self,
        project: &str,
        environment: &str,
        name: &str,
        group: &str,
        target: &Commit,
    ) {
        let mut broken = Vec::new();
        if !self.groups.contains(group) {
            broken.push(format!("no overlap: {name} applied outside {group}"));
        }
        if !self.bracket_open.contains(group) {
            broken.push(format!(
                "bracket: {name} applied outside before and finally"
            ));
        }
        if !self.tested(project, target) {
            broken.push(format!("only tested commits: {target} applied to {name}"));
        }
        if self.desired(project, environment).as_ref() != Some(target) {
            broken.push(format!(
                "no replay: {target} applied to {name}, which the main branch does not ask for"
            ));
        }
        if self.live(name).map(|(commit, _)| commit).as_ref() == Some(target) {
            broken.push(format!(
                "no replay: {target} applied again to {name}, already live"
            ));
        }
        if environment == "prod" {
            broken.extend(self.check_prod(project, name, target));
        }
        self.violations.extend(broken);
    }

    /// *After*, soak and *approvals* for a release to `prod`.
    fn check_prod(&self, project: &str, name: &str, target: &Commit) -> Vec<String> {
        let mut broken = Vec::new();
        let Some((run, _, waived)) = self.newest_request(project, "prod") else {
            return vec![format!("named approvers: {name} applied with no request")];
        };
        if !waived.iter().any(|gate| gate.as_str() == "after") {
            let staging = format!("staging:{project}");
            match self.was_live.get(&(staging.clone(), target.clone())) {
                Some(since) => {
                    let soaked = self.wall.since_epoch().saturating_sub(since.since_epoch());
                    if soaked < Duration::from_secs(3600) {
                        broken.push(format!(
                            "only tested commits: {target} soaked {soaked:?} in {staging}"
                        ));
                    }
                }
                None => broken.push(format!(
                    "only tested commits: {target} was never live on every instance of {staging}"
                )),
            }
        }
        let requester = self.runs[usize::try_from(run - 1).expect("a small run")]
            .actor
            .clone();
        let approved = std::iter::once(requester)
            .chain(self.approvers_of(project, run))
            .any(|person| person == "alice" || self.teams["org/owners"].contains(&person));
        if !approved {
            broken.push(format!(
                "named approvers: {target} applied to {name} without an approval"
            ));
        }
        broken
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

/// GitHub, faked over the ledger, for one job or for no job. The core's
/// tests cannot reach the real client, which lives in `urepo-ext`, so
/// GitHub is faked here at the trait; `urepo_sys::sim::GitHub` models the
/// same service over HTTP for the client's own tests.
pub(crate) struct FakeGitHub {
    shared: Shared,
    /// The job's release, and the prefixes of the record names it may
    /// write: its project in its environment, and the projects a contract
    /// binds to it, which a joint release moves (Table 4, *independence*).
    job: Option<(String, Vec<String>)>,
    /// The job's index in the ledger's job logs.
    index: usize,
}

impl FakeGitHub {
    /// GitHub over `shared`, for no job.
    pub(crate) fn over(shared: &Shared) -> Self {
        Self {
            shared: Arc::clone(shared),
            job: None,
            index: 0,
        }
    }

    /// Waits as every fake call does, and counts the call.
    async fn answer(&self, sys: &dyn Sys) {
        pause(sys, &self.shared).await;
        lock(&self.shared).github_calls += 1;
    }

    fn guard(&self, ledger: &mut Ledger, name: &str) {
        if let Some((release, prefixes)) = &self.job
            && !prefixes
                .iter()
                .any(|prefix| name == prefix || name.starts_with(&format!("{prefix}:")))
        {
            ledger.violations.push(format!(
                "independence: the job of {release} wrote a record of {name}"
            ));
        }
    }
}

impl GitHub for FakeGitHub {
    fn deployment_records<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
    ) -> Answer<'call, Vec<DeploymentRecord>> {
        Box::pin(async move {
            self.answer(sys).await;
            let ledger = lock(&self.shared);
            Ok(ledger
                .records
                .iter()
                .filter(|record| record.environment == environment)
                .cloned()
                .collect())
        })
    }

    fn create_deployment_record<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
        commit: &'call Commit,
    ) -> Answer<'call, DeploymentId> {
        Box::pin(async move {
            self.answer(sys).await;
            let wall = sys.wall();
            let mut ledger = lock(&self.shared);
            self.guard(&mut ledger, environment);
            if let Some((release, _)) = &self.job {
                let released = environment
                    .rsplit_once(':')
                    .map_or(environment, |(prefix, _)| prefix);
                let released = released.to_owned();
                match ledger.owners.get(&released) {
                    Some(owner) if *owner != self.index => ledger.violations.push(format!(
                        "no overlap: the job of {release} releases {released} while another job does"
                    )),
                    _ => {
                        ledger.owners.insert(released, self.index);
                    }
                }
            }
            ledger.jobs[self.index]
                .created
                .push((environment.to_owned(), commit.clone()));
            let id = DeploymentId(ledger.records.len() as u64 + 1);
            ledger.records.push(DeploymentRecord {
                id,
                environment: environment.to_owned(),
                commit: commit.clone(),
                state: DeploymentState::InProgress,
                updated: wall,
            });
            Ok(id)
        })
    }

    fn set_deployment_state<'call>(
        &'call self,
        sys: &'call dyn Sys,
        record: DeploymentId,
        state: DeploymentState,
    ) -> Answer<'call, ()> {
        Box::pin(async move {
            self.answer(sys).await;
            let wall = sys.wall();
            let mut ledger = lock(&self.shared);
            let index = usize::try_from(record.0 - 1).expect("a small id");
            let name = ledger.records[index].environment.clone();
            self.guard(&mut ledger, &name);
            let entry = &mut ledger.records[index];
            entry.state = state;
            entry.updated = wall;
            ledger.note_live(&name, wall);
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

    fn team_member<'call>(
        &'call self,
        sys: &'call dyn Sys,
        team: &'call str,
        account: &'call str,
    ) -> Answer<'call, bool> {
        Box::pin(async move {
            self.answer(sys).await;
            let ledger = lock(&self.shared);
            Ok(ledger
                .teams
                .get(team)
                .is_some_and(|members| members.iter().any(|member| member == account)))
        })
    }

    fn dispatch_release<'call>(
        &'call self,
        sys: &'call dyn Sys,
        inputs: &'call ReleaseInputs,
    ) -> Answer<'call, ()> {
        Box::pin(async move {
            self.answer(sys).await;
            lock(&self.shared).dispatches.push(inputs.clone());
            Ok(())
        })
    }

    fn release_records<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
    ) -> Answer<'call, Vec<ReleaseRecord>> {
        Box::pin(async move {
            self.answer(sys).await;
            let ledger = lock(&self.shared);
            Ok(ledger
                .release_records
                .iter()
                .filter(|(under, _)| under == environment)
                .map(|(_, found)| found.clone())
                .collect())
        })
    }

    fn create_release_record<'call>(
        &'call self,
        sys: &'call dyn Sys,
        environment: &'call str,
        record: &'call Record,
    ) -> Answer<'call, DeploymentId> {
        Box::pin(async move {
            self.answer(sys).await;
            let mut ledger = lock(&self.shared);
            ledger.write_record(environment, record.clone(), ACTIONS_ACCOUNT);
            Ok(DeploymentId(
                RECORD_BASE + ledger.release_records.len() as u64 - 1,
            ))
        })
    }

    fn release_run<'call>(
        &'call self,
        sys: &'call dyn Sys,
        run: u64,
    ) -> Answer<'call, Option<ReleaseRun>> {
        Box::pin(async move {
            self.answer(sys).await;
            Ok(lock(&self.shared)
                .runs
                .iter()
                .find(|found| found.id == run)
                .cloned())
        })
    }
}

/// The inputs of a dispatch.
pub(crate) fn inputs(
    action: Action,
    project: &str,
    environment: &str,
    target: &Commit,
    with: &[&str],
    waived: &[Gate],
) -> ReleaseInputs {
    ReleaseInputs {
        action,
        project: project.parse().expect("a name"),
        with: with
            .iter()
            .map(|name| name.parse().expect("a name"))
            .collect(),
        environment: environment.parse().expect("a name"),
        commit: target.clone(),
        reason: (!waived.is_empty()).then(|| "urgent".to_owned()),
        overrides: waived.to_vec(),
    }
}

/// The record a dispatch writes for `member`.
pub(crate) fn record_of(
    inputs: &ReleaseInputs,
    member: &str,
    actor: &str,
    run: u64,
    request: Option<u64>,
) -> Record {
    Record {
        action: inputs.action,
        project: inputs.project.clone(),
        with: inputs.with.clone(),
        member: member.parse().expect("a name"),
        environment: inputs.environment.clone(),
        commit: inputs.commit.clone(),
        overrides: inputs.overrides.clone(),
        reason: inputs.reason.clone(),
        actor: actor.to_owned(),
        run,
        request,
    }
}

/// The history of the main branch, faked over the ledger.
pub(crate) struct FakeHistory {
    shared: Shared,
}

impl FakeHistory {
    /// The history over `shared`.
    pub(crate) fn over(shared: &Shared) -> Self {
        Self {
            shared: Arc::clone(shared),
        }
    }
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

    fn is_ancestor<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        branch: &'call str,
    ) -> Answer<'call, bool> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            assert_eq!(branch, "main", "releases read the main branch");
            Ok(lock(&self.shared).index(commit).is_some())
        })
    }

    fn files<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        folders: &'call [PathBuf],
    ) -> Answer<'call, Vec<PathBuf>> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            let ledger = lock(&self.shared);
            let index = ledger
                .index(commit)
                .expect("trees are listed at main commits");
            Ok(ledger
                .files
                .iter()
                .filter(|(path, versions)| {
                    versions.iter().any(|(written, _)| *written <= index)
                        && folders
                            .iter()
                            .any(|folder| folder.as_os_str().is_empty() || path.starts_with(folder))
                })
                .map(|(path, _)| path.clone())
                .collect())
        })
    }

    fn file<'call>(
        &'call self,
        sys: &'call dyn Sys,
        commit: &'call Commit,
        path: &'call Path,
    ) -> Answer<'call, Option<String>> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            let ledger = lock(&self.shared);
            if let Some(text) = ledger.constant.get(path) {
                return Ok(Some(text.clone()));
            }
            let index = ledger
                .index(commit)
                .expect("files are read at main commits");
            Ok(ledger.files.get(path).and_then(|versions| {
                versions
                    .iter()
                    .rev()
                    .find(|(written, _)| *written <= index)
                    .map(|(_, text)| text.clone())
            }))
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

    fn image_digest<'call>(
        &'call self,
        sys: &'call dyn Sys,
        project: &'call ProjectName,
        image: &'call ImageName,
        commit: &'call Commit,
    ) -> Answer<'call, Option<String>> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            let key = (project.to_string(), image.to_string(), commit.clone());
            Ok(lock(&self.shared).images.get(&key).cloned())
        })
    }

    fn compatible<'call>(
        &'call self,
        sys: &'call dyn Sys,
        check: &'call TaskAddress,
        commit: &'call Commit,
        peer: &'call Commit,
    ) -> Answer<'call, bool> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            let key = compatible_key(check, commit, peer);
            Ok(lock(&self.shared).compatible.contains(&key))
        })
    }
}

/// The trusted record of a contract's check, as [`Trusted::compatible`]
/// reads it.
fn compatible_key(check: &TaskAddress, commit: &Commit, peer: &Commit) -> (String, Commit, Commit) {
    (check.to_string(), commit.clone(), peer.clone())
}

/// The scheduler, faked: it runs nothing, notes `before` and `finally` of
/// its job, and fails `before` as often as the ledger says. It notes each
/// `prepare` with its root, and fails it when the ledger says.
pub(crate) struct FakeTasks {
    shared: Shared,
    job: usize,
}

impl TaskRunner for FakeTasks {
    fn run<'call>(
        &'call self,
        sys: &'call dyn Sys,
        tasks: &'call [TaskAddress],
    ) -> BoxFuture<'call, Result<TasksOutcome, Error>> {
        Box::pin(async move {
            pause(sys, &self.shared).await;
            let mut ledger = lock(&self.shared);
            check_release_context(sys, &mut ledger, self.job);
            let failed = !tasks.is_empty() && (ledger.fail_before || ledger.fails());
            let unreachable = ledger.before_unreachable && ledger.jobs[self.job].task_runs == 0;
            ledger
                .ran_tasks
                .push(tasks.iter().map(ToString::to_string).collect());
            let log = &mut ledger.jobs[self.job];
            log.task_runs += 1;
            let group = log.group.clone();
            if log.task_runs == 1 {
                log.before_ran = true;
                if unreachable {
                    return Err(StoreError::Remote {
                        address: "s3://bucket".to_owned(),
                        action: "read v1/records".to_owned(),
                        reason: "no answer".to_owned(),
                    }
                    .into());
                }
                if !failed {
                    ledger.bracket_open.insert(group);
                }
            } else {
                log.finally_ran = true;
                ledger.bracket_open.remove(&group);
                return Ok(TasksOutcome::Succeeded);
            }
            Ok(if failed {
                TasksOutcome::Failed {
                    output: "pause failed".to_owned(),
                }
            } else {
                TasksOutcome::Succeeded
            })
        })
    }

    fn prepare<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        root: &'call Path,
        tasks: &'call [TaskAddress],
    ) -> BoxFuture<'call, Result<TasksOutcome, Error>> {
        Box::pin(async move {
            let mut ledger = lock(&self.shared);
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

/// Notes a violation unless the tasks of job `job` see the release the job
/// applies, and the commit of a deployment record it created for it.
fn check_release_context(sys: &dyn Sys, ledger: &mut Ledger, job: usize) {
    let read = |name: &str| sys.variable(name).unwrap_or_default();
    let project = read(ReleaseAddress::PROJECT);
    let environment = read(ReleaseAddress::ENVIRONMENT);
    let commit = read(ReleaseAddress::COMMIT);
    let from = read(ReleaseAddress::FROM);
    ledger
        .contexts
        .push(format!("{project} {environment} {commit} '{from}'"));
    let log = &ledger.jobs[job];
    let prefix = format!("{environment}:{project}");
    let recorded = log.created.iter().any(|(name, created)| {
        name.split(':').take(2).collect::<Vec<_>>().join(":") == prefix
            && created.as_str() == commit
    });
    if format!("{project}@{environment}") != log.address || !recorded {
        let violation = format!(
            "context: the tasks of {} saw {project}@{environment} at `{commit}`",
            log.address
        );
        ledger.violations.push(violation);
    }
}

/// The four fakes of one job.
pub(crate) struct Fakes {
    github: FakeGitHub,
    history: FakeHistory,
    trusted: FakeTrusted,
    tasks: FakeTasks,
}

impl Fakes {
    /// The capabilities the gates read.
    pub(crate) fn capabilities(&self) -> Capabilities<'_> {
        Capabilities {
            github: &self.github,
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
    job: usize,
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        if let Ok(mut ledger) = self.shared.lock() {
            ledger.groups.remove(&self.group);
            ledger.bracket_open.remove(&self.group);
            ledger.owners.retain(|_, owner| *owner != self.job);
        }
    }
}

/// A workspace, its graph, and its outside world.
pub(crate) struct Lab {
    pub(crate) files: Vec<(String, String)>,
    pub(crate) graph: Graph,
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
        let mut ledger = Ledger::new(&files, projects, seed);
        ledger
            .teams
            .insert("org/owners".to_owned(), vec!["bob".to_owned()]);
        Self {
            files,
            graph,
            shared: Arc::new(Mutex::new(ledger)),
        }
    }

    /// A lab over `files`, loading their graph.
    pub(crate) fn custom(files: Vec<(String, String)>, projects: &[(&str, &[&str])]) -> Self {
        let graph = load_graph(&files);
        Self::with_graph(files, graph, projects, 0)
    }

    /// The standard world of three projects, `a` and `c` bound by the
    /// contract `api`.
    pub(crate) fn standard(seed: u64) -> Self {
        Self::standard_with(load_graph(&standard_files()), seed)
    }

    /// The standard world with its graph already loaded.
    pub(crate) fn standard_with(graph: Graph, seed: u64) -> Self {
        let lab = Self::with_graph(
            standard_files(),
            graph,
            &[("a", &[]), ("b", &["a"]), ("c", &[])],
            seed,
        );
        lab.ledger().bound = vec!["a".to_owned(), "c".to_owned()];
        lab
    }

    /// The ledger.
    pub(crate) fn ledger(&self) -> MutexGuard<'_, Ledger> {
        lock(&self.shared)
    }

    /// Writes the files into `world` and teaches it the `deploy` command,
    /// which fails as often as the ledger says.
    pub(crate) fn install(&self, world: &mut World) {
        for (path, text) in &self.files {
            world.files_mut().write(path, text.as_bytes());
        }
        let shared = Arc::clone(&self.shared);
        world.process(move |invocation| {
            let script = invocation.script()?;
            let mut words = script.split(' ');
            if words.next() != Some("deploy") {
                return None;
            }
            let parts: Vec<&str> = words.collect();
            let [project, environment, instance, target] = parts[..] else {
                return None;
            };
            let target: Commit = target.parse().ok()?;
            let mut ledger = lock(&shared);
            ledger.on_apply(project, environment, instance, &target);
            let name = format!("{environment}:{project}:{instance}");
            let status = i32::from(ledger.fail_applies.contains(&name) || ledger.fails());
            Some(Behaviour::exit(status).lasting(Duration::from_millis(5)))
        });
    }

    /// The fakes of a job for `group`, or of no job.
    pub(crate) fn fakes(&self, job: Option<&ReleaseAddress>) -> Fakes {
        let mut ledger = lock(&self.shared);
        let index = ledger.jobs.len();
        ledger.jobs.push(JobLog {
            group: job
                .map(|address| release::concurrency_group(&self.graph, address))
                .unwrap_or_default(),
            address: job.map(ToString::to_string).unwrap_or_default(),
            ..JobLog::default()
        });
        drop(ledger);
        Fakes {
            github: FakeGitHub {
                shared: Arc::clone(&self.shared),
                index,
                job: job.map(|address| {
                    let ledger = lock(&self.shared);
                    let project = address.project.to_string();
                    let mut projects = vec![project.clone()];
                    if ledger.bound.contains(&project) {
                        projects.clone_from(&ledger.bound);
                    }
                    let prefixes = projects
                        .iter()
                        .map(|project| format!("{}:{project}", address.environment))
                        .collect();
                    (address.to_string(), prefixes)
                }),
            },
            history: FakeHistory {
                shared: Arc::clone(&self.shared),
            },
            trusted: FakeTrusted {
                shared: Arc::clone(&self.shared),
            },
            tasks: FakeTasks {
                shared: Arc::clone(&self.shared),
                job: index,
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
        let jobs: Vec<(Fakes, usize, &ReleaseAddress)> = addresses
            .iter()
            .map(|address| {
                let fakes = self.fakes(Some(address));
                let index = fakes.tasks.job;
                (fakes, index, address)
            })
            .collect();
        world.run(async |sys| {
            let runs = jobs.iter().map(|(fakes, index, address)| async move {
                let group = release::concurrency_group(&self.graph, address);
                while !lock(&self.shared).groups.insert(group.clone()) {
                    sys.sleep(Duration::from_millis(3)).await;
                }
                let _guard = GroupGuard {
                    shared: Arc::clone(&self.shared),
                    group,
                    job: *index,
                };
                let session = self.session(sys);
                let view = release::ci_apply(
                    &session,
                    fakes.capabilities(),
                    &fakes.tasks,
                    address,
                    dry_run,
                )
                .await;
                let mut ledger = lock(&self.shared);
                let log = ledger.jobs[*index].clone();
                if log.before_ran && !log.finally_ran {
                    ledger.violations.push(format!(
                        "bracket: the job of {address} ended without finally"
                    ));
                }
                drop(ledger);
                view
            });
            future::join_all(runs).await
        })
    }

    /// Runs `urepo ci apply --list`.
    pub(crate) fn list(&self, world: &mut World) -> Outcome<Result<CiApplyListView, Error>> {
        let fakes = self.fakes(None);
        world
            .run(async |sys| release::ci_apply_list(&self.session(sys), fakes.capabilities()).await)
    }

    /// Dispatches the release workflow on the main branch as `actor` and
    /// runs `urepo ci request` in it.
    pub(crate) fn dispatched(
        &self,
        world: &mut World,
        inputs: ReleaseInputs,
        actor: &str,
    ) -> Outcome<Result<CiRequestView, Error>> {
        let fakes = self.fakes(None);
        world.run(async |sys| {
            let wall = sys.wall();
            let run = {
                let mut ledger = lock(&self.shared);
                ledger.wall = wall;
                ledger.dispatch(&inputs, actor, "main")
            };
            let request = ReleaseRequest {
                inputs,
                actor: actor.to_owned(),
                run,
            };
            release::ci_request(
                &self.session(sys),
                fakes.capabilities(),
                &request,
                DryRun::Off,
            )
            .await
        })
    }

    /// Runs `urepo ci request` for a request of `project@prod` at `target`
    /// by `actor`, waiving `waived`.
    pub(crate) fn request(
        &self,
        world: &mut World,
        project: &str,
        target: &Commit,
        waived: &[&str],
        actor: &str,
    ) -> Outcome<Result<CiRequestView, Error>> {
        let waived: Vec<Gate> = waived
            .iter()
            .map(|gate| gate.parse().expect("a gate"))
            .collect();
        let inputs = inputs(Action::Request, project, "prod", target, &[], &waived);
        self.dispatched(world, inputs, actor)
    }

    /// Runs `urepo ci request` for a request of `project@prod` with its
    /// partners `with` at `target` by `actor`, waiving `waived`.
    pub(crate) fn request_with(
        &self,
        world: &mut World,
        project: &str,
        with: &[&str],
        target: &Commit,
        waived: &[&str],
        actor: &str,
    ) -> Outcome<Result<CiRequestView, Error>> {
        let waived: Vec<Gate> = waived
            .iter()
            .map(|gate| gate.parse().expect("a gate"))
            .collect();
        let inputs = inputs(Action::Request, project, "prod", target, with, &waived);
        self.dispatched(world, inputs, actor)
    }

    /// Runs `urepo ci request` for an approval by `approver` of the newest
    /// request of `project@prod`.
    pub(crate) fn approve(
        &self,
        world: &mut World,
        project: &str,
        approver: &str,
    ) -> Outcome<Result<CiRequestView, Error>> {
        let (_, target, _) = self
            .ledger()
            .newest_request(project, "prod")
            .expect("a request to approve");
        let inputs = inputs(Action::Approve, project, "prod", &target, &[], &[]);
        self.dispatched(world, inputs, approver)
    }

    /// A session over the lab's graph on the simulated machine of `sys`.
    pub(crate) fn session<'call>(&self, sys: &'call dyn Sys) -> Session<'call> {
        Session::resolved(
            sys,
            self.graph.clone(),
            Registry::new(&[], Vec::new()).expect("no extension is enabled"),
            session::outside(),
        )
    }

    /// Runs any core function with the fakes of no job.
    /// `urepo release plan` of `address`, as a call.
    pub(crate) fn plan(
        &self,
        world: &mut World,
        address: &ReleaseAddress,
        commit: Option<&Commit>,
        instance: Option<&urepo_core::model::InstanceName>,
    ) -> Result<release::ReleasePlanView, Error> {
        let fakes = self.fakes(None);
        world
            .run(async |sys| {
                release::plan(
                    &self.session(sys),
                    fakes.capabilities(),
                    Some(&fakes.tasks),
                    address,
                    commit,
                    instance,
                )
                .await
            })
            .finished()
            .expect("a call without faults finishes")
    }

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
    let registry = Registry::new(&[], Vec::new()).expect("no extension is enabled");
    let loaded = world.run(async |sys| {
        let configuration = Configuration::load(sys, Path::new(ROOT), &[])?;
        Graph::load(sys, &configuration, &registry).await
    });
    loaded
        .finished()
        .expect("loading runs without faults")
        .expect("the fixture's graph loads")
}

/// The wall clock inside `prod`'s window: 2026-01-01T07:00:00Z, which is
/// 02:00 in New York.
pub(crate) fn inside_window() -> Timestamp {
    Timestamp::from_unix(Duration::from_secs(1_767_250_800))
}

/// The wall clock outside `prod`'s window: 2026-01-01T18:00:00Z, 13:00 in
/// New York.
pub(crate) fn outside_window() -> Timestamp {
    Timestamp::from_unix(Duration::from_secs(1_767_290_400))
}
