//! The two rules of a deploy, requests, builds, and `auto`, over many seeds
//! of a simulated world, with a forge, a history, and a deploy extension
//! that keep what they are asked.

mod builds;
mod requests;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex};

use std::time::Duration;

use urepo_api::{
    Bucket, Build, BuildAnswer, BuildQuestion, Change, Commit, Config, Deploy, DeployConfig,
    DeployRecord, DeployState, Environment, ExtensionError, Extensions, Forge, ForgeChecks,
    ForgeDeploys, ForgeFile, History, HistoryError, Job, Link, Mark, Marks, Person, Project,
    Request, RunAnswer, RunQuestion, Services, TaskName, TaskOutcome, Tasks, TasksError, Workspace,
};
use urepo_sys::sim::{self, World};
use urepo_sys::{BoxFuture, Instant, Sys};

use crate::checkout::Checkout;
use crate::deploy::build::Local;
use crate::deploy::{Action, DeployError, Deployer, Deploys, Options, Source, Step, Why};

/// The commits of `main`: the start, then a change to `c`, then a change to
/// `d`.
const START: &str = "8d2c7f0";
const CHANGE_C: &str = "3e1f0c2";
const CHANGE_D: &str = "7b9d4a5";

fn commit(text: &str) -> Commit {
    text.parse().unwrap()
}

/// The files that git tracks in the repository of the tests.
static TRACKED: LazyLock<Vec<String>> = LazyLock::new(|| {
    ["a/app.py", "c/index.html", "d/prices.py"]
        .map(str::to_owned)
        .to_vec()
});

/// The builds of the repository of the tests, at `/repo`, with the cache
/// of `/home`.
fn local<'a>(
    sys: &'a dyn Sys,
    config: &'a Config,
    projects: &'a [Project],
    extensions: &'a Extensions,
    tasks: &'a dyn Tasks,
    bucket: Option<&'a dyn Bucket>,
) -> Local<'a> {
    local_at(
        Path::new("/home"),
        sys,
        config,
        projects,
        extensions,
        tasks,
        bucket,
    )
}

/// The same, with the cache of `home`, as another machine has it.
fn local_at<'a>(
    home: &'a Path,
    sys: &'a dyn Sys,
    config: &'a Config,
    projects: &'a [Project],
    extensions: &'a Extensions,
    tasks: &'a dyn Tasks,
    bucket: Option<&'a dyn Bucket>,
) -> Local<'a> {
    let checkout = Checkout {
        sys,
        root: Path::new("/repo"),
        home,
        config,
        files: &TRACKED,
        tracked: &TRACKED,
        projects,
        extensions,
    };
    Local::new(&checkout, tasks, bucket, &PLAIN)
}

/// The history that writes the folder of a build.
static PLAIN: TestHistory = TestHistory {
    more: Vec::new(),
    checkout: None,
    files: BTreeMap::new(),
};

/// What the forge holds.
#[derive(Default)]
struct Held {
    marks: BTreeMap<Commit, Marks>,
    deployments: Vec<DeployRecord>,
    requests: Vec<String>,
}

struct TestForge {
    job: Job,
    /// Whether its environments accept branches other than `main`.
    open: bool,
    /// The environment whose record the forge cannot read, or `None`.
    broken: Option<&'static str>,
    /// The person who asks, or `None` when the forge cannot tell.
    person: Option<Person>,
    held: Arc<Mutex<Held>>,
}

impl TestForge {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap()
    }
}

impl Forge for TestForge {
    fn name(&self) -> &str {
        "test"
    }
}

impl ForgeChecks for TestForge {
    fn checks(
        &self,
        _: &dyn Sys,
        _config: &Config,
        _projects: &[Project],
    ) -> Result<Vec<ForgeFile>, ExtensionError> {
        Ok(Vec::new())
    }

    fn marks<'a>(
        &'a self,
        _: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>> {
        Box::pin(async move { Ok(self.held().marks.get(commit).cloned()) })
    }
}

impl ForgeDeploys for TestForge {
    fn record<'a>(
        &'a self,
        _: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<DeployRecord>, ExtensionError>> {
        Box::pin(async move {
            if self.broken == Some(environment) {
                return Err(ExtensionError::new(format!(
                    "the forge refused the record of {environment}\n  fix: try again"
                )));
            }
            let mut found: Vec<DeployRecord> = self
                .held()
                .deployments
                .iter()
                .filter(|deployment| {
                    deployment.build.project == project && deployment.environment == environment
                })
                .cloned()
                .collect();
            found.reverse();
            Ok(found)
        })
    }

    fn add_record<'a>(
        &'a self,
        _: &'a dyn Sys,
        deployment: &'a DeployRecord,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            let mut held = self.held();
            let id = held.deployments.len().to_string();
            held.deployments.push(DeployRecord {
                id: id.clone(),
                ..deployment.clone()
            });
            Ok(id)
        })
    }

    fn set_state<'a>(
        &'a self,
        _: &'a dyn Sys,
        id: &'a str,
        state: DeployState,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            let index: usize = id.parse().unwrap();
            self.held().deployments[index].state = state;
            Ok(())
        })
    }

    fn request<'a>(
        &'a self,
        _: &'a dyn Sys,
        request: &'a Request,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            self.held().requests.push(format!(
                "{}@{} {}",
                request.project,
                request.environment,
                request.commit.short()
            ));
            Ok(())
        })
    }

    fn only_main<'a>(
        &'a self,
        _: &'a dyn Sys,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            if self.open {
                Err(ExtensionError::new(format!(
                    "{environment} accepts deploys from branches other than main\n  fix: let {environment} accept only main"
                )))
            } else {
                Ok(())
            }
        })
    }

    fn person<'a>(&'a self, _: &'a dyn Sys) -> BoxFuture<'a, Result<Person, ExtensionError>> {
        Box::pin(async move {
            self.person
                .clone()
                .ok_or_else(|| ExtensionError::new("the forge cannot tell who asks\n  fix: log in"))
        })
    }

    fn job(&self, _: &dyn Sys) -> Job {
        self.job.clone()
    }
}

/// A commit of a branch, with marks and records, that is not on `main`.
const BRANCH: &str = "a4c2e88";

/// `main` with three commits, checked out at the newest, the text of
/// `urepo.toml` at some of them, and a commit of a branch.
#[derive(Default)]
struct TestHistory {
    /// The commits of `main` after the three, oldest first.
    more: Vec<Change>,
    /// The commit of the checkout, when it is not the newest of `main`.
    checkout: Option<Commit>,
    /// The text of `urepo.toml` at a commit.
    files: BTreeMap<Commit, String>,
}

impl TestHistory {
    fn changes(&self) -> Vec<Change> {
        let mut changes: Vec<Change> = [
            (START, vec!["a/app.py", "c/index.html", "d/prices.py"]),
            (CHANGE_C, vec!["c/index.html"]),
            (CHANGE_D, vec!["d/prices.py"]),
        ]
        .into_iter()
        .map(|(sha, files)| Change {
            commit: commit(sha),
            parent: None,
            files: files.into_iter().map(str::to_owned).collect(),
        })
        .collect();
        changes.extend(self.more.iter().cloned());
        for index in 1..changes.len() {
            changes[index].parent = Some(changes[index - 1].commit.clone());
        }
        changes
    }

    fn newest(&self) -> Commit {
        self.changes().last().unwrap().commit.clone()
    }
}

impl History for TestHistory {
    fn checkout<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(async { Ok(self.checkout.clone().unwrap_or_else(|| self.newest())) })
    }

    fn main<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(async { Ok(self.newest()) })
    }

    fn changes<'a>(
        &'a self,
        since: Option<&'a Commit>,
        until: &'a Commit,
    ) -> BoxFuture<'a, Result<Vec<Change>, HistoryError>> {
        Box::pin(async move {
            let changes = self.changes();
            let position = |wanted: &Commit| {
                changes
                    .iter()
                    .position(|change| &change.commit == wanted)
                    .ok_or_else(|| HistoryError {
                        message: format!("{wanted} is not on main\n  fix: none, it is a test"),
                    })
            };
            if position(until).is_err() {
                return Ok(Vec::new());
            }
            let start = match since {
                Some(since) => position(since)? + 1,
                None => 0,
            };
            let end = position(until)? + 1;
            Ok(changes[start..end.max(start)].to_vec())
        })
    }

    fn on_main<'a>(&'a self, commit: &'a Commit) -> BoxFuture<'a, Result<bool, HistoryError>> {
        Box::pin(async move { Ok(self.changes().iter().any(|change| &change.commit == commit)) })
    }

    fn commits<'a>(&'a self, digits: &'a str) -> BoxFuture<'a, Result<Vec<Commit>, HistoryError>> {
        Box::pin(async move {
            let mut known: Vec<Commit> = self
                .changes()
                .into_iter()
                .map(|change| change.commit)
                .collect();
            known.push(commit(BRANCH));
            Ok(known
                .into_iter()
                .filter(|known| known.as_str().starts_with(digits))
                .collect())
        })
    }

    /// The folder of a commit holds no file of git here: only what the
    /// caller puts there.
    fn tree<'a>(
        &'a self,
        _commit: &'a Commit,
        folder: &'a Path,
    ) -> BoxFuture<'a, Result<PathBuf, HistoryError>> {
        Box::pin(async move { Ok(folder.to_path_buf()) })
    }

    fn read<'a>(
        &'a self,
        commit: &'a Commit,
        _path: &'a str,
    ) -> BoxFuture<'a, Result<Option<Vec<u8>>, HistoryError>> {
        Box::pin(async move { Ok(self.files.get(commit).map(|text| text.clone().into_bytes())) })
    }
}

/// Reads a `urepo.toml` of a test: each line `<project> <deploy>` gives a
/// project that deploys with that extension. A line `[env] <name>`,
/// `passthrough <name>`, or `ignore <folder>` sets that part of the file.
fn parse(text: &str) -> Option<Config> {
    let mut config = Config::default();
    for line in text.lines() {
        let (project, deploy) = line.split_once(' ')?;
        match project {
            "[env]" => {
                config.env.insert(deploy.to_owned(), "1".to_owned());
                continue;
            }
            "passthrough" => {
                config.passthrough.push(deploy.to_owned());
                continue;
            }
            "ignore" => {
                config.ignore.push(deploy.to_owned());
                continue;
            }
            _ => {}
        }
        let written = urepo_api::ProjectConfig {
            deploy: Some(DeployConfig {
                extension: Some(deploy.to_owned()),
                ..DeployConfig::default()
            }),
            ..urepo_api::ProjectConfig::default()
        };
        config.projects.insert(project.to_owned(), written);
    }
    Some(config)
}

/// No local services.
struct NoServices;

impl Services for NoServices {
    fn name(&self) -> &str {
        "none"
    }
}

/// Tasks that pass, and count what they run.
#[derive(Default)]
struct TestTasks {
    ran: Mutex<Vec<TaskName>>,
    installed: Mutex<Vec<String>>,
}

impl Tasks for TestTasks {
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>> {
        Box::pin(async move {
            self.ran.lock().unwrap().push(task.clone());
            Ok(TaskOutcome::Ran)
        })
    }

    fn install<'a>(&'a self, project: &'a str) -> BoxFuture<'a, Result<(), TasksError>> {
        Box::pin(async move {
            self.installed.lock().unwrap().push(project.to_owned());
            Ok(())
        })
    }
}

/// A deploy extension whose build runs `build` and keeps `dist`, whose run
/// takes a second and fails in `failing`, and whose `verify` fails in
/// `unverified`. It keeps each run, and how many runs of each project and
/// environment overlap.
struct TestDeploy {
    failing: Option<&'static str>,
    unverified: Option<&'static str>,
    runs: Mutex<Vec<String>>,
    running: Mutex<BTreeMap<String, usize>>,
    overlaps: Mutex<Vec<String>>,
    /// How long a run takes.
    seconds: u64,
    /// When each run started and ended, by its address.
    spans: Mutex<Vec<(String, Instant, Instant)>>,
}

impl Deploy for TestDeploy {
    fn name(&self) -> &str {
        "test"
    }

    fn build<'a>(
        &'a self,
        _: &'a dyn Sys,
        question: &'a BuildQuestion,
        tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(async move {
            let task = TaskName::new(&question.project.name, "build");
            tasks
                .run(&task)
                .await
                .map_err(|error| ExtensionError::new(error.message))?;
            Ok(BuildAnswer {
                keep: vec![format!("{}/dist", question.project.path)],
                image: None,
            })
        })
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            let address = format!("{}@{}", question.project.name, question.environment);
            self.runs.lock().unwrap().push(format!(
                "{address} {} from {}",
                question.build.commit.short(),
                question.files.display()
            ));
            let before = {
                let mut running = self.running.lock().unwrap();
                let count = running.entry(address.clone()).or_default();
                *count += 1;
                *count
            };
            if before > 1 {
                self.overlaps.lock().unwrap().push(address.clone());
            }
            let start = sys.now();
            sys.sleep(Duration::from_secs(self.seconds)).await;
            self.spans
                .lock()
                .unwrap()
                .push((address.clone(), start, sys.now()));
            *self.running.lock().unwrap().get_mut(&address).unwrap() -= 1;
            if self.failing == Some(question.environment.as_str())
                || self.failing == Some(address.as_str())
            {
                return Err(ExtensionError::new("the host refused"));
            }
            Ok(RunAnswer {})
        })
    }

    fn verify<'a>(
        &'a self,
        _: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            if self.unverified == Some(question.environment.as_str()) {
                return Err(ExtensionError::new("the smoke test failed"));
            }
            Ok(RunAnswer {})
        })
    }
}

fn project(name: &str, needs: &[&str], deployed: bool) -> Project {
    Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "python".to_owned(),
        workspace: Workspace {
            path: name.to_owned(),
            ..Workspace::default()
        },
        locked: None,
        needs: needs
            .iter()
            .map(|needed| Link {
                project: (*needed).to_owned(),
                from: "urepo.toml".to_owned(),
                only_tests: false,
            })
            .collect(),
        deploy: deployed.then(|| DeployConfig {
            extension: Some("test".to_owned()),
            ..DeployConfig::default()
        }),
        tasks: Vec::new(),
        services: None,
        tools: Vec::new(),
        failure: None,
    }
}

/// `a` and `c` deploy; `a` needs `d`.
fn projects() -> Vec<Project> {
    vec![
        project("a", &["d"], /* deployed */ true),
        project("c", &[], /* deployed */ true),
        project("d", &[], /* deployed */ false),
    ]
}

fn config(auto_qa: bool) -> Config {
    Config {
        environments: ["dev", "qa", "prod"]
            .iter()
            .map(|name| Environment {
                name: (*name).to_owned(),
                auto: *name == "dev" || (auto_qa && *name == "qa"),
                approve: Vec::new(),
            })
            .collect(),
        ..Config::default()
    }
}

/// A forge where each environment runs `START` of `a` and `c`, and where
/// the checks of each commit passed for `passed`.
fn forge(here: bool, passed: &[&str]) -> TestForge {
    let mut held = Held::default();
    for project in ["a", "c"] {
        for environment in ["dev", "qa", "prod"] {
            let id = held.deployments.len().to_string();
            held.deployments.push(DeployRecord {
                id,
                environment: environment.to_owned(),
                build: Build {
                    project: project.to_owned(),
                    commit: commit(START),
                    digest: format!("start-{project}"),
                    keep: vec![format!("{project}/dist")],
                    image: None,
                },
                state: DeployState::Succeeded,
                by: None,
                force: None,
            });
        }
    }
    for sha in [START, CHANGE_C, CHANGE_D] {
        let projects = ["a", "c", "d"]
            .iter()
            .map(|project| {
                let mark = if passed.contains(project) {
                    Mark::Passed
                } else {
                    Mark::Failed
                };
                ((*project).to_owned(), mark)
            })
            .collect();
        held.marks.insert(commit(sha), Marks { projects });
    }
    TestForge {
        job: job(here),
        open: false,
        broken: None,
        person: None,
        held: Arc::new(Mutex::new(held)),
    }
}

/// The deploy job of `main` when `here`, or else a laptop.
fn job(here: bool) -> Job {
    if here {
        Job::Ci {
            branch: "main".to_owned(),
            deploys: true,
        }
    } else {
        Job::Laptop
    }
}

/// Deploys `addresses` one after another, and returns each result. An
/// address can name a commit after a space, as `--commit` does.
fn deploy(
    world: &mut World,
    config: &Config,
    extensions: &Extensions,
    tasks: &TestTasks,
    addresses: &[&str],
) -> Vec<Result<Vec<Step>, DeployError>> {
    deploy_all(
        world,
        &TestHistory::default(),
        &projects(),
        config,
        extensions,
        tasks,
        addresses,
    )
    .into_iter()
    .map(|result| {
        result.and_then(|deploys| match deploys.held.into_iter().next() {
            Some(held) => match held.why {
                Why::Failed(error) => Err(error),
                Why::Waits(needed) => panic!("{} waits for {needed}", held.project),
                Why::Checking(commit) => panic!("{} waits for the check of {commit}", held.project),
            },
            None => Ok(deploys.steps),
        })
    })
    .collect()
}

/// Deploys `addresses` of `projects` one after another, and returns each
/// result whole.
fn deploy_all(
    world: &mut World,
    history: &TestHistory,
    projects: &[Project],
    config: &Config,
    extensions: &Extensions,
    tasks: &TestTasks,
    addresses: &[&str],
) -> Vec<Result<Deploys, DeployError>> {
    for project in projects {
        world.files_mut().write(
            format!("/repo/{}/dist/index.html", project.name),
            project.name.clone(),
        );
    }
    world
        .run(async |sys| {
            let builds = local(sys, config, projects, extensions, tasks, None);
            let deployer = Deployer {
                sys,
                root: PathBuf::from("/repo"),
                config,
                projects,
                extensions,
                history,
                tasks,
                builds: &builds,
                parse,
            };
            let mut results = Vec::new();
            for address in addresses {
                let (address, force) = match address.strip_suffix(" --force") {
                    Some(address) => (address, Some("the reason".to_owned())),
                    None => (*address, None),
                };
                let (address, dry_run) = match address.strip_suffix(" --dry-run") {
                    Some(address) => (address, true),
                    None => (address, false),
                };
                let (address, named) = match address.split_once(' ') {
                    Some((address, named)) => (address, Some(commit(named))),
                    None => (address, None),
                };
                results.push(
                    deployer
                        .deploy(
                            address,
                            &Options {
                                commit: named,
                                dry_run,
                                force,
                                ..Options::default()
                            },
                        )
                        .await,
                );
            }
            results
        })
        .finished()
        .unwrap()
}

fn test_deploy(failing: Option<&'static str>, unverified: Option<&'static str>) -> TestDeploy {
    TestDeploy {
        failing,
        unverified,
        runs: Mutex::new(Vec::new()),
        running: Mutex::new(BTreeMap::new()),
        overlaps: Mutex::new(Vec::new()),
        seconds: 1,
        spans: Mutex::new(Vec::new()),
    }
}

/// Deploys `address` with `options`, with the builds of `local`.
#[expect(clippy::too_many_arguments, reason = "each part of a deploy of a test")]
fn deploy_with(
    world: &mut World,
    history: &TestHistory,
    projects: &[Project],
    config: &Config,
    extensions: &Extensions,
    tasks: &TestTasks,
    address: &str,
    options: &Options,
) -> Result<Deploys, DeployError> {
    world
        .run(async |sys| {
            let builds = local(sys, config, projects, extensions, tasks, None);
            let deployer = Deployer {
                sys,
                root: PathBuf::from("/repo"),
                config,
                projects,
                extensions,
                history,
                tasks,
                builds: &builds,
                parse,
            };
            deployer.deploy(address, options).await
        })
        .finished()
        .unwrap()
}

fn extensions(forge: TestForge, failing: Option<&'static str>) -> Extensions {
    Extensions {
        languages: Vec::new(),
        deploys: vec![Box::new(test_deploy(failing, None))],
        forge: Box::new(forge),
        services: Box::new(NoServices),
    }
}

fn shown(steps: &[Step]) -> Vec<String> {
    steps
        .iter()
        .map(|step| {
            let from = step.from.as_ref().map_or("none", Commit::short);
            format!(
                "{}@{} {from} to {} {:?}",
                step.project,
                step.environment,
                step.to.short(),
                step.action
            )
        })
        .collect()
}

#[test]
fn the_first_environment_takes_main_for_each_changed_project_and_builds_it_once() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["all@dev", "all@qa"],
        );
        assert_eq!(
            shown(results[0].as_ref().unwrap()),
            [
                "c@dev 8d2c7f0 to 7b9d4a5 Deployed",
                "a@dev 8d2c7f0 to 7b9d4a5 Deployed"
            ]
        );
        assert_eq!(
            shown(results[1].as_ref().unwrap()),
            [
                "c@qa 8d2c7f0 to 7b9d4a5 Deployed",
                "a@qa 8d2c7f0 to 7b9d4a5 Deployed"
            ]
        );
        let built: Vec<String> = tasks
            .ran
            .lock()
            .unwrap()
            .iter()
            .map(ToString::to_string)
            .collect();
        assert_eq!(built, ["c:build", "a:build"]);
    });
}

#[test]
fn a_request_goes_only_to_an_environment_that_accepts_only_main() {
    sim::check(|world| {
        let mut forge = forge(false, &["a", "c", "d"]);
        forge.open = true;
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@dev --dry-run"],
        );
        for result in &results {
            assert_eq!(
                result.as_ref().unwrap_err().to_string(),
                "dev accepts deploys from branches other than main\n  fix: let dev accept only main"
            );
        }
        assert!(held.lock().unwrap().requests.is_empty());
    });
}

#[test]
fn a_job_of_the_forge_for_a_branch_deploys_nothing_and_requests_nothing() {
    for deploys in [false, true] {
        sim::check(|world| {
            let mut forge = forge(true, &["a", "c", "d"]);
            forge.job = Job::Ci {
                branch: "feature".to_owned(),
                deploys,
            };
            let held = Arc::clone(&forge.held);
            let start = held.lock().unwrap().deployments.len();
            let extensions = extensions(forge, None);
            let tasks = TestTasks::default();
            let results = deploy(
                world,
                &config(false),
                &extensions,
                &tasks,
                &["c@qa 7b9d4a5", "c@dev"],
            );
            assert_eq!(
                results[0].as_ref().unwrap_err().to_string(),
                "c@qa cannot take 7b9d4a5 from the branch feature: only main deploys\n  fix: merge feature into main, and run urepo deploy c@qa"
            );
            assert_eq!(
                results[1].as_ref().unwrap_err().to_string(),
                "c@dev cannot take 7b9d4a5 from the branch feature: only main deploys\n  fix: merge feature into main, and run urepo deploy c@dev"
            );
            let held = held.lock().unwrap();
            assert!(held.requests.is_empty());
            assert_eq!(held.deployments.len(), start);
        });
    }
}

#[test]
fn a_deploy_job_on_a_checkout_that_is_not_on_main_deploys_nothing() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        assert!(deploy(world, &config(false), &extensions, &tasks, &["c@dev"])[0].is_ok());
        let deployed = held.lock().unwrap().deployments.len();
        let branch = TestHistory {
            checkout: Some(commit(BRANCH)),
            ..TestHistory::default()
        };
        let results = deploy_all(
            world,
            &branch,
            &projects(),
            &config(false),
            &extensions,
            &tasks,
            &["c@qa 7b9d4a5"],
        );
        assert_eq!(
            results[0]
                .as_ref()
                .err()
                .map(ToString::to_string)
                .as_deref(),
            Some(
                "c@qa cannot take 7b9d4a5 from the checkout a4c2e88: only main deploys\n  fix: run the deploy job on a checkout of main"
            )
        );
        assert_eq!(held.lock().unwrap().deployments.len(), deployed);
    });
}

#[test]
fn a_laptop_requests_and_deploys_nothing() {
    sim::check(|world| {
        let forge = forge(false, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy(world, &config(false), &extensions, &tasks, &["c@dev"]);
        assert_eq!(
            shown(results[0].as_ref().unwrap()),
            ["c@dev 8d2c7f0 to 7b9d4a5 Requested"]
        );
        assert_eq!(held.lock().unwrap().requests, ["c@dev 7b9d4a5"]);
        assert!(tasks.ran.lock().unwrap().is_empty());
    });
}

#[test]
fn rule_one_refuses_a_commit_whose_checks_did_not_pass_for_a_project_that_it_needs() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c"]), None);
        let tasks = TestTasks::default();
        let results = deploy(world, &config(false), &extensions, &tasks, &["a@dev"]);
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "a@dev cannot take 7b9d4a5: the check of d failed at 7b9d4a5\n  fix: correct d, and merge the fix"
        );
        assert!(tasks.ran.lock().unwrap().is_empty());
    });
}

#[test]
fn rule_two_refuses_a_commit_that_the_environment_before_never_ran() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let projects = projects();
        let config = config(false);
        let (ran, never) = world
            .run(async |sys| {
                let history = TestHistory::default();
                let builds = local(sys, &config, &projects, &extensions, &tasks, None);
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &history,
                    tasks: &tasks,
                    builds: &builds,
                    parse,
                };
                let ran = deployer
                    .check_rules(&projects[1], 1, &commit(START), /* force */ false)
                    .await;
                let never = deployer
                    .check_rules(&projects[1], 1, &commit(CHANGE_C), /* force */ false)
                    .await;
                (ran, never)
            })
            .finished()
            .unwrap();
        assert_eq!(ran, Ok(()));
        assert_eq!(
            never.unwrap_err().to_string(),
            "c@qa cannot take 3e1f0c2: dev never ran it\n  fix: urepo deploy c@dev, or urepo deploy c@qa --commit 3e1f0c2 --force \"the reason\""
        );
    });
}

#[test]
fn a_later_environment_takes_the_build_that_the_one_before_runs() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@qa", "c@prod"],
        );
        let shown: Vec<Vec<String>> = results
            .iter()
            .map(|result| shown(result.as_ref().unwrap()))
            .collect();
        assert_eq!(
            shown,
            [
                ["c@dev 8d2c7f0 to 7b9d4a5 Deployed"],
                ["c@qa 8d2c7f0 to 7b9d4a5 Deployed"],
                ["c@prod 8d2c7f0 to 7b9d4a5 Deployed"]
            ]
        );
        assert_eq!(tasks.ran.lock().unwrap().len(), 1, "one build");
        let held = held.lock().unwrap();
        let builds: Vec<&Build> = held
            .deployments
            .iter()
            .filter(|deployment| deployment.build.commit == commit(CHANGE_D))
            .map(|deployment| &deployment.build)
            .collect();
        assert_eq!(builds.len(), 3);
        assert!(builds.iter().all(|build| *build == builds[0]), "{builds:?}");
    });
}

/// `run` reads the folder of the build: the repository at the commit of
/// the build, with its kept files, in a folder of its own that is removed
/// after, and never the checkout.
#[test]
fn a_run_uses_the_folder_of_the_build_and_never_the_checkout() {
    sim::check(|world| {
        let deploy = Arc::new(test_deploy(None, None));
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(Shared(Arc::clone(&deploy)))],
            forge: Box::new(forge(true, &["a", "c", "d"])),
            services: Box::new(NoServices),
        };
        let tasks = TestTasks::default();
        let results = deploy_all(
            world,
            &TestHistory::default(),
            &projects(),
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@qa"],
        );
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        let runs = deploy.runs.lock().unwrap();
        assert_eq!(runs.len(), 2);
        for run in runs.iter() {
            let (_, folder) = run.split_once(" from ").unwrap();
            assert!(
                folder.starts_with("/home/cache/trees/") && folder.ends_with("/repo"),
                "{run}"
            );
        }
        assert!(
            !world
                .files()
                .paths()
                .any(|path| path.starts_with("/home/cache/trees")
                    && path != Path::new("/home/cache/trees")),
            "the folder of the build is removed"
        );
    });
}

#[test]
fn a_deploy_asks_for_no_other_deploy_and_installs_first() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy(world, &config(true), &extensions, &tasks, &["c@dev"]);
        assert_eq!(
            shown(results[0].as_ref().unwrap()),
            ["c@dev 8d2c7f0 to 7b9d4a5 Deployed"],
            "the job of qa, an automatic environment, deploys it after this job"
        );
        assert!(held.lock().unwrap().requests.is_empty());
        assert_eq!(*tasks.installed.lock().unwrap(), ["c"]);
        assert_eq!(tasks.ran.lock().unwrap().len(), 1);
    });
}

#[test]
fn the_build_the_marks_and_the_record_are_of_the_commit_of_the_checkout() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        held.lock()
            .unwrap()
            .marks
            .get_mut(&commit(CHANGE_D))
            .unwrap()
            .projects
            .insert("c".to_owned(), Mark::Failed);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy(world, &config(false), &extensions, &tasks, &["c@dev"]);
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "c@dev cannot take 7b9d4a5: the check of c failed at 7b9d4a5\n  fix: correct c, and merge the fix"
        );
        assert!(tasks.ran.lock().unwrap().is_empty());
        held.lock()
            .unwrap()
            .marks
            .get_mut(&commit(CHANGE_D))
            .unwrap()
            .projects
            .insert("c".to_owned(), Mark::Passed);
        deploy(world, &config(false), &extensions, &tasks, &["c@dev"])[0]
            .as_ref()
            .unwrap();
        let held = held.lock().unwrap();
        let record = held.deployments.last().unwrap();
        assert_eq!(
            (record.environment.as_str(), record.build.commit.short()),
            ("dev", CHANGE_D)
        );
    });
}

#[test]
fn a_request_deploys_the_commit_that_it_names_or_is_refused() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &[
                "c@dev 3e1f0c2",
                "c@dev 7b9d4a5",
                "c@qa 3e1f0c2",
                "c@qa 7b9d4a5",
                "c@prod 3e1f",
            ],
        );
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "c@dev cannot take 3e1f0c2: dev takes 7b9d4a5 now\n  fix: urepo deploy c@dev"
        );
        assert_eq!(
            shown(results[1].as_ref().unwrap()),
            ["c@dev 8d2c7f0 to 7b9d4a5 Deployed"]
        );
        assert_eq!(
            results[2].as_ref().unwrap_err().to_string(),
            "c@qa cannot take 3e1f0c2: dev never ran it\n  fix: urepo deploy c@dev, or urepo deploy c@qa --commit 3e1f0c2 --force \"the reason\""
        );
        assert_eq!(
            shown(results[3].as_ref().unwrap()),
            ["c@qa 8d2c7f0 to 7b9d4a5 Deployed"]
        );
        assert_eq!(
            results[4].as_ref().unwrap_err().to_string(),
            "c@prod cannot take 3e1f0c2: qa never ran it\n  fix: urepo deploy c@qa, or urepo deploy c@prod --commit 3e1f0c2 --force \"the reason\""
        );
    });
}

/// A later environment takes exactly the build that the one before runs:
/// when its kept files are gone, or are not those of the build, it is
/// refused, and nothing is built. A rollback to that commit makes a new
/// build from the files of the commit, and says so.
#[test]
fn a_build_that_is_gone_is_refused_in_a_later_environment_and_made_again_only_for_a_rollback() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        deploy(world, &config(false), &extensions, &tasks, &["c@dev"])[0]
            .as_ref()
            .unwrap();
        let kept: Vec<PathBuf> = world
            .files()
            .paths()
            .filter(|path| path.starts_with("/home/cache/builds") && path.ends_with("index.html"))
            .map(Path::to_path_buf)
            .collect();
        for path in kept {
            world.files_mut().write(&path, "changed");
        }
        let records = held.lock().unwrap().deployments.len();
        let results = deploy(world, &config(false), &extensions, &tasks, &["c@qa"]);
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "c@qa cannot take 7b9d4a5: the build of c that dev runs is gone\n  fix: add a bucket to [cache] in urepo.toml, so each machine finds the builds of the others"
        );
        assert_eq!(tasks.ran.lock().unwrap().len(), 1, "nothing is built");
        assert_eq!(held.lock().unwrap().deployments.len(), records);
        let mut newer = held.lock().unwrap().deployments.last().unwrap().clone();
        newer.environment = "qa".to_owned();
        held.lock().unwrap().deployments.push(newer);
        let rollback = format!("c@qa {START}");
        let results = deploy(world, &config(false), &extensions, &tasks, &[&rollback]);
        let error = results[0].as_ref().unwrap_err();
        assert!(
            matches!(
                error,
                DeployError::Part(ExtensionError::NotBuilt { what })
                    if what == "a build from the files of another commit"
            ),
            "a rollback makes the build again from its commit: {error}"
        );
    });
}

/// The checkout holds another commit than the deploy: the build is made
/// from the files of the commit that it deploys, through `remake`, and
/// never from the checkout.
#[test]
fn a_build_of_another_commit_than_the_checkout_is_made_from_its_files() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let error = deploy_with(
            world,
            &TestHistory {
                checkout: Some(commit(START)),
                ..TestHistory::default()
            },
            &projects(),
            &config(false),
            &extensions,
            &tasks,
            "c@dev",
            &Options::default(),
        )
        .unwrap_err();
        assert!(
            matches!(
                error,
                DeployError::Part(ExtensionError::NotBuilt { ref what })
                    if what == "a build from the files of another commit"
            ),
            "{error}"
        );
        assert!(tasks.ran.lock().unwrap().is_empty());
    });
}

#[test]
fn a_run_that_fails_leaves_the_environment_failed_and_not_live() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), Some("dev"));
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@qa"],
        );
        let failed = &results[0].as_ref().unwrap()[0];
        assert_eq!(failed.action, Action::Failed);
        assert_eq!(failed.failure.as_deref(), Some("  the host refused"));
        assert_eq!(
            results[1].as_ref().unwrap_err().to_string(),
            "c@qa runs 8d2c7f0, which dev runs, and the newest deploy of c to dev failed\n  fix: correct c, and merge the fix",
            "a request never says that qa already runs it"
        );
        let projects = projects();
        let config = config(false);
        let rows = world
            .run(async |sys| {
                let history = TestHistory::default();
                let builds = local(sys, &config, &projects, &extensions, &tasks, None);
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &history,
                    tasks: &tasks,
                    builds: &builds,
                    parse,
                };
                deployer.status().await.unwrap()
            })
            .finished()
            .unwrap();
        let dev = &rows[1].cells[0];
        assert_eq!(
            (
                rows[1].project.as_str(),
                dev.commit.as_ref().map(Commit::short)
            ),
            ("c", Some(START))
        );
        assert!(dev.failed);
        assert_eq!(dev.behind, 1);
    });
}

#[test]
fn a_project_that_is_not_deployed_is_refused() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["d@dev", "c@stage", "c"],
        );
        let errors: Vec<String> = results
            .iter()
            .map(|result| result.as_ref().unwrap_err().to_string())
            .collect();
        assert_eq!(
            errors,
            [
                "d is not deployed\n  fix: add deploy = \"<extension>\" to [project.d] in urepo.toml",
                "stage is not an environment\n  fix: use one of dev, qa, prod",
                "c is not a deploy\n  fix: write it as project@environment, such as a@qa",
            ]
        );
    });
}

#[test]
fn the_first_run_of_a_build_keeps_its_files() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        deploy(world, &config(false), &extensions, &tasks, &["c@dev"]);
        let kept: Vec<&Path> = world
            .files()
            .paths()
            .filter(|path| path.starts_with("/home/cache/builds") && path.ends_with("index.html"))
            .collect();
        assert_eq!(kept.len(), 1, "{kept:?}");
        assert!(kept[0].ends_with("c/dist/index.html"));
    });
}

/// `a` and `c` deploy, `b` deploys and needs `a`, and `a` needs `d`.
fn linked() -> Vec<Project> {
    vec![
        project("a", &["d"], /* deployed */ true),
        project("b", &["a"], /* deployed */ true),
        project("c", &[], /* deployed */ true),
        project("d", &[], /* deployed */ false),
    ]
}

#[test]
fn all_goes_on_when_one_fails_and_what_needs_it_waits() {
    sim::check(|world| {
        let forge = forge(true, &["a", "b", "c", "d"]);
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(test_deploy(Some("a@dev"), None))],
            forge: Box::new(forge),
            services: Box::new(NoServices),
        };
        let tasks = TestTasks::default();
        let results = deploy_all(
            world,
            &TestHistory::default(),
            &linked(),
            &config(false),
            &extensions,
            &tasks,
            &["all@dev"],
        );
        let deploys = results[0].as_ref().unwrap();
        assert_eq!(
            shown(&deploys.steps),
            [
                "c@dev 8d2c7f0 to 7b9d4a5 Deployed",
                "a@dev 8d2c7f0 to 7b9d4a5 Failed"
            ]
        );
        let held: Vec<String> = deploys
            .held
            .iter()
            .map(|held| match &held.why {
                Why::Failed(error) => format!("{} {error}", held.project),
                Why::Waits(needed) => format!("{} waits for {needed}", held.project),
                Why::Checking(commit) => {
                    format!("{} waits for the check of {commit}", held.project)
                }
            })
            .collect();
        assert_eq!(held, ["b waits for a"]);
        assert!(deploys.failed());
    });
}

/// `after` of a deploy table orders the deploys of one wave and links
/// nothing else: `c` goes after `a`, and waits when `a` fails.
#[test]
fn a_deploy_goes_after_the_deploys_that_after_names() {
    for failing in [None, Some("a@dev")] {
        sim::check(|world| {
            let mut projects = projects();
            projects[1].deploy.as_mut().unwrap().after = vec!["a".to_owned()];
            let deploy = Arc::new(test_deploy(failing, None));
            let extensions = Extensions {
                languages: Vec::new(),
                deploys: vec![Box::new(Shared(Arc::clone(&deploy)))],
                forge: Box::new(forge(true, &["a", "c", "d"])),
                services: Box::new(NoServices),
            };
            let tasks = TestTasks::default();
            let results = deploy_all(
                world,
                &TestHistory::default(),
                &projects,
                &config(false),
                &extensions,
                &tasks,
                &["all@dev"],
            );
            let deploys = results[0].as_ref().unwrap();
            let spans = deploy.spans.lock().unwrap();
            let span = |address: &str| spans.iter().find(|span| span.0 == address).cloned();
            let a = span("a@dev").expect("a deploys");
            match failing {
                None => {
                    let c = span("c@dev").expect("c deploys");
                    assert!(c.1 >= a.2, "c starts after a ends: {spans:?}");
                    assert!(!deploys.failed());
                }
                Some(_) => {
                    assert!(span("c@dev").is_none(), "c waits for a");
                    assert!(matches!(&deploys.held[0].why, Why::Waits(name) if name == "a"));
                }
            }
        });
    }
}

#[test]
fn a_cell_that_the_forge_cannot_read_is_unknown_and_the_others_show() {
    sim::check(|world| {
        let mut forge = forge(true, &["a", "c", "d"]);
        forge.broken = Some("qa");
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let projects = projects();
        let config = config(false);
        let history = TestHistory::default();
        let rows = world
            .run(async |sys| {
                let builds = local(sys, &config, &projects, &extensions, &tasks, None);
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &history,
                    tasks: &tasks,
                    builds: &builds,
                    parse,
                };
                deployer.status().await.unwrap()
            })
            .finished()
            .unwrap();
        for row in &rows {
            let shown: Vec<(Option<String>, bool)> = row
                .cells
                .iter()
                .map(|cell| {
                    (
                        cell.commit.as_ref().map(|commit| commit.short().to_owned()),
                        cell.unknown.is_some(),
                    )
                })
                .collect();
            assert_eq!(
                shown,
                [
                    (Some(START.to_owned()), false),
                    (None, true),
                    (Some(START.to_owned()), false)
                ],
                "{}",
                row.project
            );
        }
    });
}

#[test]
fn the_first_environment_keeps_what_it_runs_while_the_newest_check_runs() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        forge.held().marks.remove(&commit(CHANGE_D));
        let held = Arc::clone(&forge.held);
        let start = held.lock().unwrap().deployments.len();
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy_all(
            world,
            &TestHistory::default(),
            &projects(),
            &config(false),
            &extensions,
            &tasks,
            &["all@dev"],
        );
        let deploys = results[0].as_ref().unwrap();
        assert!(deploys.steps.is_empty());
        let waiting: Vec<(String, Why)> = deploys
            .held
            .iter()
            .map(|held| (held.project.clone(), held.why.clone()))
            .collect();
        assert_eq!(
            waiting,
            [
                ("c".to_owned(), Why::Checking(CHANGE_D.to_owned())),
                ("a".to_owned(), Why::Checking(CHANGE_D.to_owned()))
            ]
        );
        assert_eq!(held.lock().unwrap().deployments.len(), start);
    });
}

#[test]
fn a_deploy_of_the_build_that_the_environment_runs_does_nothing_and_others_go_together() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let deploy = Arc::new(test_deploy(None, None));
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(Shared(Arc::clone(&deploy)))],
            forge: Box::new(forge),
            services: Box::new(NoServices),
        };
        let tasks = TestTasks::default();
        let projects = projects();
        let config = config(false);
        world.files_mut().write("/repo/a/dist/index.html", "a");
        world.files_mut().write("/repo/c/dist/index.html", "c");
        let (first, second, other) = world
            .run(async |sys| {
                let history = TestHistory::default();
                let builds = local(sys, &config, &projects, &extensions, &tasks, None);
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &history,
                    tasks: &tasks,
                    builds: &builds,
                    parse,
                };
                let options = Options::default();
                let first = deployer.deploy("c@dev", &options).await;
                let (second, other) = futures::join!(
                    deployer.deploy("c@dev", &options),
                    deployer.deploy("a@dev", &options),
                );
                (first, second, other)
            })
            .finished()
            .unwrap();
        let actions: Vec<Action> = [first, second, other]
            .into_iter()
            .map(|result| result.unwrap().steps[0].action)
            .collect();
        assert_eq!(
            actions,
            [Action::Deployed, Action::Runs, Action::Deployed],
            "the second deploy of c finds the build already there"
        );
        assert!(deploy.overlaps.lock().unwrap().is_empty());
        let runs = deploy.runs.lock().unwrap().len();
        assert_eq!(runs, 2);
        let held = held.lock().unwrap();
        assert!(
            held.deployments
                .iter()
                .all(|deployment| deployment.state == DeployState::Succeeded)
        );
    });
}

/// A deploy extension that tests keep a hold of.
struct Shared(Arc<TestDeploy>);

impl Deploy for Shared {
    fn name(&self) -> &str {
        self.0.name()
    }

    fn build<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a BuildQuestion,
        tasks: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        self.0.build(sys, question, tasks)
    }

    fn run<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        self.0.run(sys, question)
    }
}

#[test]
fn a_verify_that_fails_fails_the_deploy_and_the_next_environment_refuses_it() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(test_deploy(None, Some("dev")))],
            forge: Box::new(forge),
            services: Box::new(NoServices),
        };
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@qa 7b9d4a5"],
        );
        let failed = &results[0].as_ref().unwrap()[0];
        assert_eq!(failed.action, Action::Failed);
        assert_eq!(failed.failure.as_deref(), Some("  the smoke test failed"));
        assert_eq!(
            results[1].as_ref().unwrap_err().to_string(),
            "c@qa cannot take 7b9d4a5: dev never ran it\n  fix: urepo deploy c@dev, or urepo deploy c@qa --commit 7b9d4a5 --force \"the reason\""
        );
    });
}

/// A deploy extension whose build pushes an image.
struct ImageDeploy;

impl Deploy for ImageDeploy {
    fn name(&self) -> &str {
        "test"
    }

    fn build<'a>(
        &'a self,
        _: &'a dyn Sys,
        question: &'a BuildQuestion,
        _: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(async move {
            Ok(BuildAnswer {
                keep: Vec::new(),
                image: Some(format!(
                    "ghcr.io/acme/{}@sha256:5b0e",
                    question.project.name
                )),
            })
        })
    }

    fn run<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async { Ok(RunAnswer {}) })
    }
}

#[test]
fn a_build_that_is_an_image_is_known_by_its_digest() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(ImageDeploy)],
            forge: Box::new(forge),
            services: Box::new(NoServices),
        };
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@qa"],
        );
        assert!(results.iter().all(Result::is_ok), "{results:?}");
        let held = held.lock().unwrap();
        let qa = held.deployments.last().unwrap();
        assert_eq!(qa.environment, "qa");
        assert_eq!(qa.build.digest, "sha256:5b0e");
        assert_eq!(
            qa.build.image.as_deref(),
            Some("ghcr.io/acme/c@sha256:5b0e")
        );
    });
}

#[test]
fn a_commit_that_is_not_on_main_never_deploys() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let marks = held.lock().unwrap().marks[&commit(START)].clone();
        held.lock().unwrap().marks.insert(commit(BRANCH), marks);
        let id = held.lock().unwrap().deployments.len().to_string();
        held.lock().unwrap().deployments.push(DeployRecord {
            id,
            environment: "dev".to_owned(),
            build: Build {
                project: "c".to_owned(),
                commit: commit(BRANCH),
                digest: "branch-c".to_owned(),
                keep: vec!["c/dist".to_owned()],
                image: None,
            },
            state: DeployState::Succeeded,
            by: None,
            force: None,
        });
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let named = format!("c@qa {BRANCH}");
        let results = deploy(world, &config(false), &extensions, &tasks, &[&named]);
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            format!(
                "c@qa cannot take {BRANCH}: {BRANCH} is not on main\n  fix: merge it into main, and run urepo deploy c@qa"
            )
        );
    });
}

/// A commit of `main` after the three that changes only `urepo.toml`.
const CHANGE_FILE: &str = "9a1b2c3";

#[test]
fn a_change_to_urepo_toml_changes_only_the_projects_whose_part_of_it_changed() {
    sim::check(|world| {
        let history = TestHistory {
            more: vec![Change {
                commit: commit(CHANGE_FILE),
                parent: None,
                files: vec!["urepo.toml".to_owned()],
            }],
            checkout: None,
            files: BTreeMap::from([
                (commit(CHANGE_D), "a test\nc test".to_owned()),
                (commit(CHANGE_FILE), "a other\nc test".to_owned()),
            ]),
        };
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let projects = projects();
        let config = config(false);
        let rows = world
            .run(async |sys| {
                let builds = local(sys, &config, &projects, &extensions, &tasks, None);
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &history,
                    tasks: &tasks,
                    builds: &builds,
                    parse,
                };
                deployer.status().await.unwrap()
            })
            .finished()
            .unwrap();
        let behind: Vec<(String, usize)> = rows
            .iter()
            .map(|row| (row.project.clone(), row.cells[1].behind))
            .collect();
        assert_eq!(behind, [("a".to_owned(), 2), ("c".to_owned(), 1)]);
    });
}

#[test]
fn a_change_to_what_every_task_reads_changes_every_project() {
    for part in ["[env] ACME", "passthrough DOCKER_HOST", "ignore vendor"] {
        sim::check(|world| {
            let history = TestHistory {
                more: vec![Change {
                    commit: commit(CHANGE_FILE),
                    parent: None,
                    files: vec!["urepo.toml".to_owned()],
                }],
                checkout: None,
                files: BTreeMap::from([
                    (commit(CHANGE_D), "a test\nc test".to_owned()),
                    (commit(CHANGE_FILE), format!("a test\nc test\n{part}")),
                ]),
            };
            let extensions = extensions(forge(true, &["a", "c", "d"]), None);
            let tasks = TestTasks::default();
            let projects = projects();
            let config = config(false);
            let rows = world
                .run(async |sys| {
                    let builds = local(sys, &config, &projects, &extensions, &tasks, None);
                    let deployer = Deployer {
                        sys,
                        root: PathBuf::from("/repo"),
                        config: &config,
                        projects: &projects,
                        extensions: &extensions,
                        history: &history,
                        tasks: &tasks,
                        builds: &builds,
                        parse,
                    };
                    deployer.status().await.unwrap()
                })
                .finished()
                .unwrap();
            let behind: Vec<(String, usize)> = rows
                .iter()
                .map(|row| (row.project.clone(), row.cells[1].behind))
                .collect();
            assert_eq!(behind, [("a".to_owned(), 2), ("c".to_owned(), 2)], "{part}");
        });
    }
}

/// A source of numbers for the generated scenarios, from the seed of the
/// world.
struct Numbers(u64);

impl Numbers {
    fn below(&mut self, bound: usize) -> usize {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut mixed = self.0;
        mixed = (mixed ^ (mixed >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        mixed = (mixed ^ (mixed >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        mixed ^= mixed >> 31;
        usize::try_from(mixed % u64::try_from(bound).unwrap()).unwrap()
    }
}

#[test]
fn no_deploy_happens_unless_both_rules_hold_for_its_one_commit() {
    sim::check(|world| {
        let mut numbers = Numbers(world.seed());
        let commits = [START, CHANGE_C, CHANGE_D, BRANCH];
        let mut held = Held::default();
        for sha in commits {
            let projects = ["a", "b", "c", "d"]
                .iter()
                .map(|project| {
                    let mark = if numbers.below(4) == 0 {
                        Mark::Failed
                    } else {
                        Mark::Passed
                    };
                    ((*project).to_owned(), mark)
                })
                .collect();
            if numbers.below(5) > 0 {
                held.marks.insert(commit(sha), Marks { projects });
            }
        }
        for project in ["a", "b", "c"] {
            for environment in ["dev", "qa", "prod"] {
                if numbers.below(3) > 0 {
                    let id = held.deployments.len().to_string();
                    held.deployments.push(DeployRecord {
                        id,
                        environment: environment.to_owned(),
                        build: Build {
                            project: project.to_owned(),
                            commit: commit([START, CHANGE_C, BRANCH][numbers.below(3)]),
                            digest: format!("start-{project}"),
                            keep: Vec::new(),
                            image: Some(format!("registry/{project}@start-{project}")),
                        },
                        state: DeployState::Succeeded,
                        by: None,
                        force: None,
                    });
                }
            }
        }
        // Each build of the record is an image, so a later environment can
        // run it on this machine, and only the rules hold a deploy.
        let start = held.deployments.len();
        let forge = TestForge {
            job: job(true),
            open: false,
            broken: None,
            person: Some(Person {
                login: "mara".to_owned(),
                again: None,
            }),
            held: Arc::new(Mutex::new(held)),
        };
        let shared = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let addresses: Vec<String> = (0..6)
            .map(|_| {
                let project = ["a", "b", "c", "all"][numbers.below(4)];
                let environment = ["dev", "qa", "prod"][numbers.below(3)];
                let named = match numbers.below(3) {
                    0 if project != "all" => format!(" {}", commits[numbers.below(4)]),
                    _ => String::new(),
                };
                let force = if numbers.below(4) == 0 {
                    " --force"
                } else {
                    ""
                };
                format!("{project}@{environment}{named}{force}")
            })
            .collect();
        let addresses: Vec<&str> = addresses.iter().map(String::as_str).collect();
        deploy_all(
            world,
            &TestHistory::default(),
            &linked(),
            &config(false),
            &extensions,
            &tasks,
            &addresses,
        );
        let held = shared.lock().unwrap();
        let projects = linked();
        let by_name = crate::links::by_name(&projects);
        // A deploy adds itself to the record only after both rules held, so
        // each deploy that it adds holds them, whatever its state is now.
        // Only a deploy that records the reason of --force skips the second.
        for (index, deployment) in held.deployments.iter().enumerate().skip(start) {
            let build = &deployment.build;
            assert_ne!(
                build.commit.short(),
                BRANCH,
                "{}@{} took a commit that is not on main: {addresses:?}",
                build.project,
                deployment.environment
            );
            let project = by_name[build.project.as_str()];
            let mut checked = vec![project];
            checked.extend(crate::links::needed(&by_name, project));
            let marks = held.marks.get(&build.commit);
            for checked in checked {
                assert_eq!(
                    marks.and_then(|marks| marks.projects.get(&checked.name)),
                    Some(&Mark::Passed),
                    "{}@{} took {} while the checks of {} did not pass: {addresses:?}",
                    build.project,
                    deployment.environment,
                    build.commit,
                    checked.name
                );
            }
            let place = ["dev", "qa", "prod"]
                .iter()
                .position(|name| *name == deployment.environment)
                .unwrap();
            if place > 0 && deployment.force.is_none() {
                let before = ["dev", "qa", "prod"][place - 1];
                let ran = held.deployments[..index].iter().any(|earlier| {
                    earlier.environment == before
                        && earlier.build.project == build.project
                        && earlier.build.commit == build.commit
                        && earlier.state == DeployState::Succeeded
                });
                assert!(
                    ran,
                    "{}@{} took {}, which {before} never ran: {addresses:?}",
                    build.project, deployment.environment, build.commit
                );
            }
        }
    });
}

/// What each environment runs, as `urepo deploy` reads it.
fn status(
    world: &mut World,
    projects: &[Project],
    extensions: &Extensions,
) -> Vec<crate::deploy::Row> {
    let config = config(false);
    let tasks = TestTasks::default();
    world
        .run(async |sys| {
            let history = TestHistory::default();
            let builds = local(sys, &config, projects, extensions, &tasks, None);
            let deployer = Deployer {
                sys,
                root: PathBuf::from("/repo"),
                config: &config,
                projects,
                extensions,
                history: &history,
                tasks: &tasks,
                builds: &builds,
                parse,
            };
            deployer.status().await.unwrap()
        })
        .finished()
        .unwrap()
}

/// A deploy whose build fails.
struct FailingBuild;

impl Deploy for FailingBuild {
    fn name(&self) -> &str {
        "test"
    }

    fn build<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a BuildQuestion,
        _: &'a dyn Tasks,
    ) -> BoxFuture<'a, Result<BuildAnswer, ExtensionError>> {
        Box::pin(async { Err(ExtensionError::new("the build broke\n  fix: correct it")) })
    }
}

/// A build that fails is a failed deploy: the cell shows `failed`, and the
/// next environment never says that it already runs it.
#[test]
fn a_build_that_fails_leaves_the_environment_failed() {
    sim::check(|world| {
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(FailingBuild)],
            forge: Box::new(forge(true, &["a", "c", "d"])),
            services: Box::new(NoServices),
        };
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@qa"],
        );
        assert!(
            results[0]
                .as_ref()
                .unwrap_err()
                .to_string()
                .contains("the build broke")
        );
        assert!(matches!(
            results[1].as_ref().unwrap_err(),
            DeployError::BeforeFailed { .. }
        ));
        let rows = status(world, &projects(), &extensions);
        let dev = &rows[1].cells[0];
        assert_eq!(rows[1].project, "c");
        assert!(dev.failed, "{dev:?}");
    });
}

/// The forge says that an environment runs a commit that `main` of this
/// clone does not hold: the cell is unknown, with the fix that fetches
/// `main`, and never counts a wrong `behind`.
#[test]
fn a_commit_that_main_of_this_clone_does_not_hold_makes_the_cell_unknown() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let mut newer = forge.held().deployments[3].clone();
        newer.build.commit = commit("fc12d17");
        forge.held().deployments.push(newer);
        let extensions = extensions(forge, None);
        let rows = status(world, &projects(), &extensions);
        let dev = &rows[1].cells[0];
        assert_eq!(
            dev.unknown.as_deref(),
            Some(
                "dev runs fc12d17 of c, and main of this clone does not hold fc12d17\n  fix: git fetch origin main"
            ),
            "{rows:?}"
        );
    });
}
