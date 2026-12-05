//! The two rules of a deploy, requests, builds, and `auto`, over many seeds
//! of a simulated world, with a forge, a history, and a deploy extension
//! that keep what they are asked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use std::time::Duration;

use urepo_api::{
    Build, BuildAnswer, BuildQuestion, Change, Commit, Config, Deploy, DeployState, Deployment,
    Environment, ExtensionError, Extensions, Forge, ForgeFile, History, HistoryError, Link, Mark,
    Marks, Project, Request, RunAnswer, RunQuestion, TaskName, TaskOutcome, Tasks, TasksError,
    Workspace,
};
use urepo_sys::sim::{self, World};
use urepo_sys::{BoxFuture, Sys};

use crate::deploy::{DeployError, Deployer, Deploys, Step, Why};

/// The commits of `main`: the start, then a change to `c`, then a change to
/// `d`.
const START: &str = "8d2c7f0";
const CHANGE_C: &str = "3e1f0c2";
const CHANGE_D: &str = "7b9d4a5";

fn commit(text: &str) -> Commit {
    text.parse().unwrap()
}

/// What the forge holds.
#[derive(Default)]
struct Held {
    marks: BTreeMap<Commit, Marks>,
    deployments: Vec<Deployment>,
    requests: Vec<String>,
}

struct TestForge {
    here: bool,
    held: Arc<Mutex<Held>>,
}

impl TestForge {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap()
    }
}

impl Forge for TestForge {
    fn name(&self) -> &'static str {
        "test"
    }

    fn checks(&self, _: &dyn Sys, _config: &Config) -> Result<Vec<ForgeFile>, ExtensionError> {
        Ok(Vec::new())
    }

    fn marks<'a>(
        &'a self,
        _: &'a dyn Sys,
        commit: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>> {
        Box::pin(async move { Ok(self.held().marks.get(commit).cloned()) })
    }

    fn record<'a>(
        &'a self,
        _: &'a dyn Sys,
        project: &'a str,
        environment: &'a str,
    ) -> BoxFuture<'a, Result<Vec<Deployment>, ExtensionError>> {
        Box::pin(async move {
            let mut found: Vec<Deployment> = self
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
        environment: &'a str,
        build: &'a Build,
        state: DeployState,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            let mut held = self.held();
            let id = held.deployments.len().to_string();
            held.deployments.push(Deployment {
                id: id.clone(),
                environment: environment.to_owned(),
                build: build.clone(),
                state,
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

    fn deploys_here(&self, _: &dyn Sys) -> bool {
        self.here
    }
}

/// `main` with three commits, checked out at the newest.
struct TestHistory;

impl TestHistory {
    fn changes() -> Vec<Change> {
        [
            (START, vec!["a/app.py", "c/index.html", "d/prices.py"]),
            (CHANGE_C, vec!["c/index.html"]),
            (CHANGE_D, vec!["d/prices.py"]),
        ]
        .into_iter()
        .map(|(sha, files)| Change {
            commit: commit(sha),
            files: files.into_iter().map(str::to_owned).collect(),
        })
        .collect()
    }
}

impl History for TestHistory {
    fn checkout<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(async { Ok(commit(CHANGE_D)) })
    }

    fn main<'a>(&'a self) -> BoxFuture<'a, Result<Commit, HistoryError>> {
        Box::pin(async { Ok(commit(CHANGE_D)) })
    }

    fn changes<'a>(
        &'a self,
        since: Option<&'a Commit>,
        until: &'a Commit,
    ) -> BoxFuture<'a, Result<Vec<Change>, HistoryError>> {
        Box::pin(async move {
            let changes = Self::changes();
            let start = since.map_or(0, |since| {
                changes
                    .iter()
                    .position(|change| &change.commit == since)
                    .unwrap()
                    + 1
            });
            let end = changes
                .iter()
                .position(|change| &change.commit == until)
                .unwrap()
                + 1;
            Ok(changes[start..end.max(start)].to_vec())
        })
    }

    fn on_main<'a>(&'a self, commit: &'a Commit) -> BoxFuture<'a, Result<bool, HistoryError>> {
        Box::pin(async move {
            Ok(Self::changes()
                .iter()
                .any(|change| &change.commit == commit))
        })
    }
}

/// Tasks that pass, and count what they run.
#[derive(Default)]
struct TestTasks {
    ran: Mutex<Vec<TaskName>>,
}

impl Tasks for TestTasks {
    fn run<'a>(&'a self, task: &'a TaskName) -> BoxFuture<'a, Result<TaskOutcome, TasksError>> {
        Box::pin(async move {
            self.ran.lock().unwrap().push(task.clone());
            Ok(TaskOutcome::Ran)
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
}

impl Deploy for TestDeploy {
    fn name(&self) -> &'static str {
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
            sys.sleep(Duration::from_secs(1)).await;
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
            })
            .collect(),
        deploy: deployed.then(|| "test".to_owned()),
        tasks: Vec::new(),
        unsupported: Vec::new(),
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
            held.deployments.push(Deployment {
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
        here,
        held: Arc::new(Mutex::new(held)),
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
    deploy_all(world, &projects(), config, extensions, tasks, addresses)
        .into_iter()
        .map(|result| {
            result.and_then(|deploys| match deploys.held.into_iter().next() {
                Some(held) => match held.why {
                    Why::Failed(error) => Err(error),
                    Why::Waits(needed) => panic!("{} waits for {needed}", held.project),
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
            let deployer = Deployer {
                sys,
                root: PathBuf::from("/repo"),
                cache: PathBuf::from("/cache"),
                config,
                projects,
                extensions,
                history: &TestHistory,
                tasks,
            };
            let mut results = Vec::new();
            for address in addresses {
                let (address, named) = match address.split_once(' ') {
                    Some((address, named)) => (address, Some(commit(named))),
                    None => (*address, None),
                };
                results.push(
                    deployer
                        .deploy(address, named.as_ref(), /* dry_run */ false)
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
    }
}

fn extensions(forge: TestForge, failing: Option<&'static str>) -> Extensions {
    Extensions {
        languages: Vec::new(),
        deploys: vec![Box::new(test_deploy(failing, None))],
        forge: Box::new(forge),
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
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    cache: PathBuf::from("/cache"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &TestHistory,
                    tasks: &tasks,
                };
                let ran = deployer.check_rules(&projects[1], 1, &commit(START)).await;
                let never = deployer
                    .check_rules(&projects[1], 1, &commit(CHANGE_C))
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
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@qa", "c@prod"],
        );
        assert_eq!(
            shown(results[0].as_ref().unwrap()),
            ["c@qa 8d2c7f0 to 8d2c7f0 Runs"]
        );
        assert_eq!(
            shown(results[1].as_ref().unwrap()),
            ["c@prod 8d2c7f0 to 8d2c7f0 Runs"]
        );
    });
}

#[test]
fn an_automatic_environment_gets_a_request_for_the_build_that_the_one_before_runs() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy(world, &config(true), &extensions, &tasks, &["c@dev"]);
        assert_eq!(
            shown(results[0].as_ref().unwrap()),
            [
                "c@dev 8d2c7f0 to 7b9d4a5 Deployed",
                "c@qa 8d2c7f0 to 7b9d4a5 Requested"
            ]
        );
        assert_eq!(held.lock().unwrap().requests, ["c@qa 7b9d4a5"]);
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
    });
}

#[test]
fn kept_files_that_are_not_those_of_the_build_are_refused() {
    sim::check(|world| {
        let extensions = extensions(forge(true, &["a", "c", "d"]), None);
        let tasks = TestTasks::default();
        deploy(world, &config(false), &extensions, &tasks, &["c@dev"])[0]
            .as_ref()
            .unwrap();
        let kept: Vec<PathBuf> = world
            .files()
            .paths()
            .filter(|path| path.starts_with("/cache/builds") && path.ends_with("index.html"))
            .map(Path::to_path_buf)
            .collect();
        for path in kept {
            world.files_mut().write(&path, "changed");
        }
        let results = deploy(world, &config(false), &extensions, &tasks, &["c@qa"]);
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "the files of the build of c at 7b9d4a5 are not on this machine, or are not the files of that build: urepo keeps the files of a build only on the machine that made it\n  fix: run each deploy job on one machine that keeps ~/.urepo/cache, with runner in [check] of urepo.toml"
        );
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
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "c@dev failed: the host refused"
        );
        assert_eq!(
            shown(results[1].as_ref().unwrap()),
            ["c@qa 8d2c7f0 to 8d2c7f0 Runs"]
        );
        let projects = projects();
        let config = config(false);
        let rows = world
            .run(async |sys| {
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    cache: PathBuf::from("/cache"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &TestHistory,
                    tasks: &tasks,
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
            .filter(|path| path.starts_with("/cache/builds") && path.ends_with("index.html"))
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
        };
        let tasks = TestTasks::default();
        let results = deploy_all(
            world,
            &linked(),
            &config(false),
            &extensions,
            &tasks,
            &["all@dev"],
        );
        let deploys = results[0].as_ref().unwrap();
        assert_eq!(shown(&deploys.steps), ["c@dev 8d2c7f0 to 7b9d4a5 Deployed"]);
        let held: Vec<String> = deploys
            .held
            .iter()
            .map(|held| match &held.why {
                Why::Failed(error) => format!("{} {error}", held.project),
                Why::Waits(needed) => format!("{} waits for {needed}", held.project),
            })
            .collect();
        assert_eq!(held, ["a a@dev failed: the host refused", "b waits for a"]);
    });
}

#[test]
fn two_deploys_of_one_project_to_one_environment_run_one_after_the_other() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        let held = Arc::clone(&forge.held);
        let deploy = Arc::new(test_deploy(None, None));
        let extensions = Extensions {
            languages: Vec::new(),
            deploys: vec![Box::new(Shared(Arc::clone(&deploy)))],
            forge: Box::new(forge),
        };
        let tasks = TestTasks::default();
        let projects = projects();
        let config = config(false);
        world.files_mut().write("/repo/a/dist/index.html", "a");
        world.files_mut().write("/repo/c/dist/index.html", "c");
        let (first, second, other) = world
            .run(async |sys| {
                let deployer = Deployer {
                    sys,
                    root: PathBuf::from("/repo"),
                    cache: PathBuf::from("/cache"),
                    config: &config,
                    projects: &projects,
                    extensions: &extensions,
                    history: &TestHistory,
                    tasks: &tasks,
                };
                futures::join!(
                    deployer.deploy("c@dev", None, /* dry_run */ false),
                    deployer.deploy("c@dev", None, /* dry_run */ false),
                    deployer.deploy("a@dev", None, /* dry_run */ false),
                )
            })
            .finished()
            .unwrap();
        assert!(first.is_ok() && second.is_ok() && other.is_ok());
        assert!(deploy.overlaps.lock().unwrap().is_empty());
        let runs = deploy.runs.lock().unwrap().len();
        assert_eq!(runs, 3);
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
    fn name(&self) -> &'static str {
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
        };
        let tasks = TestTasks::default();
        let results = deploy(
            world,
            &config(false),
            &extensions,
            &tasks,
            &["c@dev", "c@qa 7b9d4a5"],
        );
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "c@dev failed: the smoke test failed"
        );
        assert_eq!(
            results[1].as_ref().unwrap_err().to_string(),
            "c@qa cannot take 7b9d4a5: dev never ran it\n  fix: urepo deploy c@dev, or urepo deploy c@qa --commit 7b9d4a5 --force \"the reason\""
        );
    });
}

/// A deploy extension whose build pushes an image.
struct ImageDeploy;

impl Deploy for ImageDeploy {
    fn name(&self) -> &'static str {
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
        let commits = [START, CHANGE_C, CHANGE_D];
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
                    held.deployments.push(Deployment {
                        id,
                        environment: environment.to_owned(),
                        build: Build {
                            project: project.to_owned(),
                            commit: commit(commits[numbers.below(2)]),
                            digest: format!("start-{project}"),
                            keep: vec![format!("{project}/dist")],
                            image: None,
                        },
                        state: DeployState::Succeeded,
                    });
                }
            }
        }
        let start = held.deployments.len();
        let forge = TestForge {
            here: true,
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
                    0 if project != "all" => format!(" {}", commits[numbers.below(3)]),
                    _ => String::new(),
                };
                format!("{project}@{environment}{named}")
            })
            .collect();
        let addresses: Vec<&str> = addresses.iter().map(String::as_str).collect();
        deploy_all(
            world,
            &linked(),
            &config(false),
            &extensions,
            &tasks,
            &addresses,
        );
        let held = shared.lock().unwrap();
        let projects = linked();
        let by_name = crate::links::by_name(&projects);
        for (index, deployment) in held.deployments.iter().enumerate().skip(start) {
            if deployment.state != DeployState::Succeeded {
                continue;
            }
            let build = &deployment.build;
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
            if place > 0 {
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
