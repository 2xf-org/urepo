//! The two rules of a deploy, requests, builds, and `auto`, over many seeds
//! of a simulated world, with a forge, a history, and a deploy extension
//! that keep what they are asked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use urepo_api::{
    BuildAnswer, BuildQuestion, Change, Commit, Config, Deploy, DeployState, Deployment,
    Environment, ExtensionError, Extensions, Forge, ForgeFile, History, HistoryError, Link, Mark,
    Marks, Project, Request, RunAnswer, RunQuestion, TaskName, TaskOutcome, TaskRequest, Tasks,
};
use urepo_sys::sim::{self, World};
use urepo_sys::{BoxFuture, Sys};

use crate::deploy::{DeployError, Deployer, Step};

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

    fn deployments<'a>(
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
                    deployment.project == project && deployment.environment == environment
                })
                .cloned()
                .collect();
            found.reverse();
            Ok(found)
        })
    }

    fn add_deployment<'a>(
        &'a self,
        _: &'a dyn Sys,
        deployment: &'a Deployment,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        Box::pin(async move {
            let mut held = self.held();
            held.deployments.push(deployment.clone());
            Ok((held.deployments.len() - 1).to_string())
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
    fn run<'a>(
        &'a self,
        request: &'a TaskRequest,
    ) -> BoxFuture<'a, Result<TaskOutcome, ExtensionError>> {
        Box::pin(async move {
            self.ran.lock().unwrap().push(request.task.clone());
            Ok(TaskOutcome::Ran)
        })
    }
}

/// A deploy extension whose build runs `build` and keeps `dist`, and whose
/// run fails in `failing`.
struct TestDeploy {
    failing: Option<&'static str>,
    runs: Mutex<Vec<String>>,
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
            let request = TaskRequest {
                task: TaskName::new(&question.project.name, "build"),
                outputs: vec!["dist".to_owned()],
            };
            tasks.run(&request).await?;
            Ok(BuildAnswer {
                keep: vec![format!("{}/dist", question.project.path)],
            })
        })
    }

    fn run<'a>(
        &'a self,
        _: &'a dyn Sys,
        question: &'a RunQuestion,
    ) -> BoxFuture<'a, Result<RunAnswer, ExtensionError>> {
        Box::pin(async move {
            self.runs.lock().unwrap().push(format!(
                "{}@{} {} from {}",
                question.project.name,
                question.environment,
                question.build.commit.short(),
                question.files.display()
            ));
            if self.failing == Some(question.environment.as_str()) {
                return Err(ExtensionError::new("the host refused"));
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
            held.deployments.push(Deployment {
                project: project.to_owned(),
                environment: environment.to_owned(),
                commit: commit(START),
                build: format!("start-{project}"),
                keep: vec![format!("{project}/dist")],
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
    world.files_mut().write("/repo/a/dist/index.html", "a");
    world.files_mut().write("/repo/c/dist/index.html", "c");
    let projects = projects();
    world
        .run(async |sys| {
            let deployer = Deployer {
                sys,
                root: PathBuf::from("/repo"),
                cache: PathBuf::from("/cache"),
                config,
                projects: &projects,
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

fn extensions(forge: TestForge, failing: Option<&'static str>) -> Extensions {
    Extensions {
        languages: Vec::new(),
        deploys: vec![Box::new(TestDeploy {
            failing,
            runs: Mutex::new(Vec::new()),
        })],
        forge: Box::new(forge),
        services: Vec::new(),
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
            "a@dev cannot take 7b9d4a5: the checks of d did not pass at 7b9d4a5\n  fix: correct d on main, and deploy the commit that passes"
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
        let refused = world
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
        assert_eq!(refused.0, Ok(()));
        assert_eq!(
            refused.1.unwrap_err().to_string(),
            "c@qa cannot take 3e1f0c2: dev never ran it\n  fix: urepo deploy c@dev"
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
            "c@dev cannot take 7b9d4a5: the checks of c did not pass at 7b9d4a5\n  fix: correct c on main, and deploy the commit that passes"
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
            (record.environment.as_str(), record.commit.short()),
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
            "c@qa cannot take 3e1f0c2: dev never ran it\n  fix: urepo deploy c@dev"
        );
        assert_eq!(
            shown(results[3].as_ref().unwrap()),
            ["c@qa 8d2c7f0 to 7b9d4a5 Deployed"]
        );
    });
}

#[test]
fn a_deploy_waits_for_none_and_refuses_while_one_runs() {
    sim::check(|world| {
        let forge = forge(true, &["a", "c", "d"]);
        forge.held().deployments.push(Deployment {
            project: "c".to_owned(),
            environment: "dev".to_owned(),
            commit: commit(CHANGE_C),
            build: "5b0e".to_owned(),
            keep: vec!["c/dist".to_owned()],
            state: DeployState::Running,
        });
        let extensions = extensions(forge, None);
        let tasks = TestTasks::default();
        let results = deploy(world, &config(false), &extensions, &tasks, &["c@dev"]);
        assert_eq!(
            results[0].as_ref().unwrap_err().to_string(),
            "c@dev cannot take 7b9d4a5: a deploy of c to dev runs now\n  fix: wait until it ends, then urepo deploy c@dev"
        );
        assert!(tasks.ran.lock().unwrap().is_empty());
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
        let error = results[0].as_ref().unwrap_err().to_string();
        assert!(
            error.starts_with(
                "the kept files of the build of c at 7b9d4a5 are not the files of that build"
            ),
            "{error}"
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
            "the host refused"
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
