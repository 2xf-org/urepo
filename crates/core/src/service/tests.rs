use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_api::{
    Commit, Config, DeployRecord, DeployState, ExtensionError, Extensions, Forge, ForgeChecks,
    ForgeDeploys, ForgeFile, Job, Marks, Port, Ports, Project, Request, ServiceState,
    ServiceStatus, Services, ServicesConfig, ServicesQuestion,
};
use urepo_sys::sim::{self, Behaviour, World};
use urepo_sys::{BoxFuture, Child, Command, Input, Output, Signal, Stream, Sys};

use super::claim::{self, Blocks, Plan};
use super::ports;
use super::*;

/// Three blocks of four ports, so that worktrees meet often.
const SMALL: Blocks = Blocks {
    first: 20_000,
    size: 4,
    count: 3,
};

const HOME: &str = "/home/.urepo";

fn claims() -> PathBuf {
    Path::new(HOME).join("ports")
}

// The claim of a block.

#[test]
fn a_worktree_keeps_its_block() {
    let mut world = World::new(1);
    world.files_mut().create_folder("/w/one");
    let blocks = world
        .run(async |sys| {
            let first = claim::claim(sys, &claims(), SMALL, "/w/one", 2);
            let second = claim::claim(sys, &claims(), SMALL, "/w/one", 2);
            (first.ok().flatten(), second.ok().flatten())
        })
        .finished();
    let (first, second) = blocks.unwrap_or_default();
    assert!(first.is_some());
    assert_eq!(first, second);
}

#[test]
fn two_worktrees_get_two_blocks() {
    let mut world = World::new(1);
    world.files_mut().create_folder("/w/one");
    world.files_mut().create_folder("/w/two");
    let blocks = world
        .run(async |sys| {
            [
                claim::claim(sys, &claims(), SMALL, "/w/one", 2),
                claim::claim(sys, &claims(), SMALL, "/w/two", 2),
            ]
            .map(|claimed| claimed.ok().flatten())
        })
        .finished()
        .unwrap_or_default();
    assert!(blocks.iter().all(Option::is_some));
    assert_ne!(blocks[0], blocks[1]);
}

#[test]
fn the_block_of_a_worktree_that_is_gone_goes_to_another() {
    let mut world = World::new(1);
    for folder in ["/w/0", "/w/1", "/w/2", "/w/3"] {
        world.files_mut().create_folder(folder);
    }
    let found = world
        .run(async |sys| {
            let mut owned = Vec::new();
            for root in ["/w/0", "/w/1", "/w/2"] {
                owned.push(claim::claim(sys, &claims(), SMALL, root, 1).ok().flatten());
            }
            let full = claim::claim(sys, &claims(), SMALL, "/w/3", 1)
                .ok()
                .flatten();
            sys.remove(Path::new("/w/1")).ok();
            let freed = claim::claim(sys, &claims(), SMALL, "/w/3", 1)
                .ok()
                .flatten();
            let files: Vec<String> = sys
                .list(&claims())
                .unwrap_or_default()
                .into_iter()
                .map(|entry| entry.name)
                .collect();
            (owned, full, freed, files)
        })
        .finished();
    let Some((owned, full, freed, files)) = found else {
        panic!("the claims end");
    };
    assert_eq!(full, None, "three blocks hold three worktrees");
    assert_eq!(freed, owned[1]);
    let freed = freed.unwrap_or_default();
    assert!(files.contains(&format!("{freed}.1")), "{files:?}");
    assert!(!files.contains(&format!("{freed}.0")), "{files:?}");
}

#[test]
fn a_block_given_back_goes_to_another_worktree() {
    let mut world = World::new(1);
    for folder in ["/w/0", "/w/1", "/w/2", "/w/3"] {
        world.files_mut().create_folder(folder);
    }
    let found = world
        .run(async |sys| {
            let mut owned = Vec::new();
            for root in ["/w/0", "/w/1", "/w/2"] {
                owned.push(claim::claim(sys, &claims(), SMALL, root, 1).ok().flatten());
            }
            claim::release(sys, &claims(), "/w/1").ok();
            let taken = claim::claim(sys, &claims(), SMALL, "/w/3", 1)
                .ok()
                .flatten();
            (owned, taken)
        })
        .finished();
    let Some((owned, taken)) = found else {
        panic!("the claims end");
    };
    assert!(taken.is_some());
    assert_eq!(taken, owned[1]);
}

#[test]
fn a_block_whose_ports_a_program_holds_is_passed_over() {
    let mut world = World::new(1);
    world.files_mut().create_folder("/w/one");
    for port in [20_000, 20_004, 20_008] {
        world.hold_port(port);
    }
    let claimed = world
        .run(async |sys| {
            claim::claim(sys, &claims(), SMALL, "/w/one", 1)
                .ok()
                .flatten()
        })
        .finished()
        .flatten();
    assert_eq!(claimed, None);
}

/// Worktrees plan and take their claims in an order that the seed picks,
/// each from what it read before, and worktrees go away. At each step, no
/// two worktrees that are there own one block, and each owns the block
/// that it was given.
#[test]
fn no_two_worktrees_own_one_block_whatever_the_order() {
    sim::check(|world| {
        let roots: Vec<String> = (0..5).map(|index| format!("/w/{index}")).collect();
        for root in &roots {
            world.files_mut().create_folder(root);
        }
        world.files_mut().write(claims().join("1.0"), "/w/gone");
        world.run(async |sys| interleave(sys, &roots));
    });
}

/// What one worktree of [`interleave`] has done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Read,
    Planned(Plan),
    Owns(u16),
    Gone,
}

fn interleave(sys: &dyn Sys, roots: &[String]) {
    let mut steps = vec![Step::Read; roots.len()];
    for _ in 0..200 {
        let index = usize::try_from(sys.random() % roots.len() as u64).unwrap_or(0);
        let root = &roots[index];
        steps[index] = match steps[index] {
            Step::Read => match claim::plan(sys, &claims(), SMALL, root, 2) {
                Ok(Plan::Owned(block)) => Step::Owns(block),
                Ok(plan) => Step::Planned(plan),
                Err(error) => panic!("{error}"),
            },
            Step::Planned(Plan::Take { block, generation }) => {
                match claim::take(sys, &claims(), SMALL, root, block, generation) {
                    Ok(true) => Step::Owns(block),
                    Ok(false) => Step::Read,
                    Err(error) => panic!("{error}"),
                }
            }
            Step::Planned(_) => Step::Read,
            Step::Owns(_) if sys.random().is_multiple_of(8) => {
                sys.remove(Path::new(root)).ok();
                Step::Gone
            }
            other => other,
        };
        let owners: Vec<(u16, &String)> = steps
            .iter()
            .zip(roots)
            .filter_map(|(step, root)| match step {
                Step::Owns(block) => Some((*block, root)),
                _ => None,
            })
            .collect();
        for (block, root) in &owners {
            assert_eq!(
                owners.iter().filter(|(other, _)| other == block).count(),
                1,
                "two worktrees own block {block}: {steps:?}"
            );
            let plan = claim::plan(sys, &claims(), SMALL, root, 2).ok();
            assert_eq!(plan, Some(Plan::Owned(*block)), "{root} lost block {block}");
        }
    }
}

// The ports of the names.

fn project(name: &str, services: Option<ServicesConfig>) -> Project {
    Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "python".to_owned(),
        workspace: urepo_api::Workspace::default(),
        locked: None,
        needs: Vec::new(),
        deploy: None,
        tasks: Vec::new(),
        services,
        tools: Vec::new(),
        failure: None,
    }
}

fn services(compose: Option<&str>, ports: &[&str], with: &[&str]) -> Option<ServicesConfig> {
    Some(ServicesConfig {
        compose: compose.map(str::to_owned),
        ports: ports.iter().map(|port| (*port).to_owned()).collect(),
        with: with.iter().map(|with| (*with).to_owned()).collect(),
    })
}

#[test]
fn the_names_take_the_block_in_order() {
    let projects = [
        project("a", services(Some("compose.yaml"), &["a", "db"], &[])),
        project("b", None),
        project("c", services(Some("compose.yaml"), &["web"], &["a"])),
    ];
    let assigned = ports::assign(&ports::named(&projects), 20_064..20_128).unwrap_or_default();
    let shown: Vec<(String, u16)> = assigned
        .iter()
        .map(|port| (port.variable(), port.port))
        .collect();
    assert_eq!(
        shown,
        [
            ("UREPO_PORT_A_A".to_owned(), 20_064),
            ("UREPO_PORT_A_DB".to_owned(), 20_065),
            ("UREPO_PORT_C_WEB".to_owned(), 20_066),
        ]
    );
}

#[test]
fn more_names_than_a_block_holds_are_an_error() {
    let names: Vec<String> = (0..5).map(|index| format!("p{index}")).collect();
    let named: Vec<(&str, &str)> = names.iter().map(|name| ("a", name.as_str())).collect();
    let error = ports::assign(&named, SMALL.ports(0)).err();
    assert!(matches!(
        error,
        Some(ServiceError::TooManyPorts { count: 5, limit: 4 })
    ));
}

#[test]
fn two_names_that_give_one_variable_are_an_error() {
    let error = ports::assign(&[("a-b", "c"), ("a", "b-c")], SMALL.ports(0)).err();
    let message = error.map(|error| error.to_string()).unwrap_or_default();
    assert!(
        message
            .starts_with("c of a-b and b-c of a both give the variable UREPO_PORT_A_B_C\n  fix: "),
        "{message}"
    );
}

// The services of a worktree.

/// A services extension that keeps each question, and whose services run
/// after `up` and stop after `down`.
#[derive(Default)]
struct Kept {
    asked: Mutex<Vec<(String, ServicesQuestion)>>,
    running: Mutex<bool>,
}

/// [`Kept`], shared by the test and the extensions.
struct Shared(Arc<Kept>);

impl Shared {
    fn ask(&self, what: &str, question: &ServicesQuestion) {
        if let Ok(mut asked) = self.0.asked.lock() {
            asked.push((what.to_owned(), question.clone()));
        }
    }
}

impl Services for Shared {
    fn name(&self) -> &str {
        "kept"
    }

    fn up<'a>(
        &'a self,
        _: &'a dyn Sys,
        question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        self.ask("up", question);
        if let Ok(mut running) = self.0.running.lock() {
            *running = true;
        }
        Box::pin(async { Ok(()) })
    }

    fn down<'a>(
        &'a self,
        _: &'a dyn Sys,
        question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        self.ask("down", question);
        if let Ok(mut running) = self.0.running.lock() {
            *running = false;
        }
        Box::pin(async { Ok(()) })
    }

    fn status<'a>(
        &'a self,
        _: &'a dyn Sys,
        question: &'a ServicesQuestion,
    ) -> BoxFuture<'a, Result<Vec<ServiceStatus>, ExtensionError>> {
        let running = self
            .0
            .running
            .lock()
            .map(|running| *running)
            .unwrap_or(false);
        let statuses = question
            .ports
            .iter()
            .rev()
            .map(|port| ServiceStatus {
                service: port.name.clone(),
                port: running.then_some(port.port),
                state: if running {
                    ServiceState::Ready
                } else {
                    ServiceState::Stopped
                },
            })
            .collect();
        Box::pin(async move { Ok(statuses) })
    }

    fn logs(
        &self,
        sys: &dyn Sys,
        question: &ServicesQuestion,
    ) -> Result<Box<dyn Child>, ExtensionError> {
        self.ask("logs", question);
        sys.spawn(Command {
            program: "logs".to_owned(),
            arguments: Vec::new(),
            folder: question.root.clone(),
            variables: BTreeMap::new(),
            input: Input::Closed,
            output: Output::Captured,
        })
        .map_err(|error| ExtensionError::new(format!("{error}\n  fix: none")))
    }
}

struct NoForge;

impl Forge for NoForge {
    fn name(&self) -> &str {
        "none"
    }
}

impl ForgeChecks for NoForge {
    fn checks(
        &self,
        _: &dyn Sys,
        _: &Config,
        _: &[Project],
    ) -> Result<Vec<ForgeFile>, ExtensionError> {
        Ok(Vec::new())
    }

    fn marks<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a Commit,
    ) -> BoxFuture<'a, Result<Option<Marks>, ExtensionError>> {
        Box::pin(async { Ok(None) })
    }
}

impl ForgeDeploys for NoForge {
    fn record<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a str,
        _: &'a str,
    ) -> BoxFuture<'a, Result<Vec<DeployRecord>, ExtensionError>> {
        ExtensionError::later("the record")
    }

    fn add_record<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a DeployRecord,
    ) -> BoxFuture<'a, Result<String, ExtensionError>> {
        ExtensionError::later("the record")
    }

    fn set_state<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a str,
        _: DeployState,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        ExtensionError::later("the record")
    }

    fn request<'a>(
        &'a self,
        _: &'a dyn Sys,
        _: &'a Request,
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        ExtensionError::later("a request")
    }

    fn job(&self, _: &dyn Sys) -> Job {
        Job::Laptop
    }
}

/// `acme`, where `a` has a Compose file with the ports `a` and `db`, and
/// `c` runs with `a`.
fn acme() -> Vec<Project> {
    vec![
        project("a", services(Some("compose.yaml"), &["a", "db"], &[])),
        project("b", None),
        project("c", services(None, &[], &["a"])),
        project("d", None),
    ]
}

/// Runs `body` with the services of `projects` in a new world, whose root
/// is `/work/acme`.
fn with_local<T: Send>(
    world: &mut World,
    projects: &[Project],
    kept: &Arc<Kept>,
    body: impl AsyncFnOnce(&Local<'_>) -> T,
) -> Option<T> {
    world.files_mut().create_folder("/work/acme");
    let config = Config {
        name: "Acme.io".to_owned(),
        ..Config::default()
    };
    let extensions = Extensions {
        languages: Vec::new(),
        deploys: Vec::new(),
        forge: Box::new(NoForge),
        services: Box::new(Shared(Arc::clone(kept))),
    };
    world
        .run(async |sys| {
            let checkout = Checkout {
                sys,
                root: Path::new("/work/acme"),
                home: Path::new(HOME),
                config: &config,
                files: &[],
                tracked: &[],
                projects,
                extensions: &extensions,
            };
            body(&open(&checkout)).await
        })
        .finished()
}

fn names(selected: Result<Vec<&Project>, ServiceError>) -> Result<Vec<String>, String> {
    selected
        .map(|projects| {
            projects
                .iter()
                .map(|project| project.name.clone())
                .collect()
        })
        .map_err(|error| error.to_string())
}

#[test]
fn a_project_starts_with_the_services_that_it_runs_with() {
    let projects = acme();
    let kept = Arc::new(Kept::default());
    let selected = with_local(&mut World::new(1), &projects, &kept, async |local| {
        [
            names(local.select(Some("c"), ".")),
            names(local.select(None, ".")),
            names(local.select(None, "c")),
            names(local.select(Some("b"), ".")),
            names(local.select(Some("x"), ".")),
            names(local.select(None, "d")),
        ]
    });
    assert_eq!(
        selected,
        Some([
            Ok(vec!["a".to_owned()]),
            Ok(vec!["a".to_owned()]),
            Ok(vec!["a".to_owned()]),
            Err("b has no local services\n  fix: add compose to [project.b.services] in urepo.toml".to_owned()),
            Err("x is not a project\n  fix: urepo list".to_owned()),
            Err("no project below this folder has local services\n  fix: add [project.<name>.services] with compose to urepo.toml".to_owned()),
        ])
    );
}

#[test]
fn with_that_names_no_project_is_an_error() {
    let projects = vec![project("c", services(None, &[], &["x"]))];
    let kept = Arc::new(Kept::default());
    let selected = with_local(&mut World::new(1), &projects, &kept, async |local| {
        names(local.select(Some("c"), "."))
    });
    assert_eq!(
        selected,
        Some(Err(
            "c runs with x, which is not a project\n  fix: remove \"x\" from with in [project.c.services]"
                .to_owned()
        ))
    );
}

#[test]
fn up_starts_the_files_of_one_group_and_shows_each_address() {
    let projects = acme();
    let kept = Arc::new(Kept::default());
    let shown = with_local(&mut World::new(1), &projects, &kept, async |local| {
        let selected = local.select(Some("c"), ".").unwrap_or_default();
        let up = local.up(&selected).await.map_err(|error| error.to_string());
        let ports = local.ports(&projects).await.unwrap_or_default();
        (up, ports)
    });
    let Some((Ok(up), ports)) = shown else {
        panic!("up starts the services: {shown:?}");
    };
    let address = |index: usize| ports[index].port;
    assert_eq!(
        up,
        [
            Service {
                service: "a".to_owned(),
                address: Some(format!("http://localhost:{}", address(0))),
                state: ServiceState::Ready,
            },
            Service {
                service: "db".to_owned(),
                address: Some(format!("localhost:{}", address(1))),
                state: ServiceState::Ready,
            },
        ]
    );
    assert_eq!(address(1), address(0) + 1);
    let asked = kept
        .asked
        .lock()
        .map(|asked| asked.clone())
        .unwrap_or_default();
    let (what, question) = &asked[0];
    assert_eq!(what, "up");
    assert_eq!(question.files, ["a/compose.yaml"]);
    assert!(
        question.worktree.starts_with("urepo-acme_io-"),
        "{}",
        question.worktree
    );
    assert_eq!(question.worktree.len(), "urepo-acme_io-".len() + 8);
}

#[test]
fn down_stops_every_service_of_the_worktree() {
    let projects = acme();
    let kept = Arc::new(Kept::default());
    let mut world = World::new(1);
    let shown = with_local(&mut world, &projects, &kept, async |local| {
        let selected = local.select(Some("a"), ".").unwrap_or_default();
        let up = local.up(&selected).await.is_ok();
        let down = local.down().await.map_err(|error| error.to_string());
        (up, down)
    });
    let Some((true, Ok(down))) = shown else {
        panic!("up and down work: {shown:?}");
    };
    let states: Vec<(&str, Option<&str>, ServiceState)> = down
        .iter()
        .map(|service| {
            (
                service.service.as_str(),
                service.address.as_deref(),
                service.state,
            )
        })
        .collect();
    assert_eq!(
        states,
        [
            ("a", None, ServiceState::Stopped),
            ("db", None, ServiceState::Stopped),
        ]
    );
    let left: Vec<&Path> = world
        .files()
        .paths()
        .filter(|path| path.starts_with(claims()) && *path != claims())
        .collect();
    assert!(left.is_empty(), "down gives the block back: {left:?}");
}

#[test]
fn a_worktree_without_names_of_ports_claims_no_block() {
    let projects = vec![project("a", services(Some("compose.yaml"), &[], &[]))];
    let kept = Arc::new(Kept::default());
    let mut world = World::new(1);
    let ports = with_local(&mut world, &projects, &kept, async |local| {
        local
            .ports(&projects)
            .await
            .map_err(|error| error.to_string())
    });
    assert_eq!(ports, Some(Ok(Vec::<Port>::new())));
    assert!(world.files().read(claims().join("0.0")).is_none());
    assert!(
        world
            .files()
            .paths()
            .all(|path| !path.starts_with(claims()))
    );
}

#[test]
fn the_logs_go_on_until_something_asks_urepo_to_stop() {
    let projects = acme();
    let kept = Arc::new(Kept::default());
    let mut world = World::new(1);
    world.process(|invocation| {
        (invocation.command.program == "logs").then(|| {
            Behaviour::exit(0)
                .stdout("db-1  | ready to accept connections\n")
                .lasting(Duration::from_secs(3600))
        })
    });
    world.signal_after(Duration::from_secs(3599), Signal::Interrupt);
    let followed = with_local(&mut world, &projects, &kept, async |local| {
        let selected = local.select(Some("a"), ".").unwrap_or_default();
        let mut printed = Vec::new();
        let ended = local
            .follow(&selected, |chunk| {
                if chunk.stream == Stream::Out {
                    printed.extend(chunk.bytes);
                }
            })
            .await
            .map_err(|error| error.to_string());
        (ended, String::from_utf8_lossy(&printed).into_owned())
    });
    assert_eq!(
        followed,
        Some((
            Ok(Some(Signal::Interrupt)),
            "db-1  | ready to accept connections\n".to_owned()
        ))
    );
}

#[test]
fn logs_that_end_end_the_follow() {
    let projects = acme();
    let kept = Arc::new(Kept::default());
    let mut world = World::new(1);
    world.process(|invocation| (invocation.command.program == "logs").then(|| Behaviour::exit(0)));
    let followed = with_local(&mut world, &projects, &kept, async |local| {
        let selected = local.select(Some("a"), ".").unwrap_or_default();
        local
            .follow(&selected, |_| {})
            .await
            .map_err(|error| error.to_string())
    });
    assert_eq!(followed, Some(Ok(None)));
}

#[test]
fn a_task_with_services_starts_the_services_of_its_project() {
    let projects = acme();
    let kept = Arc::new(Kept::default());
    let asked = with_local(&mut World::new(1), &projects, &kept, async |local| {
        let ports: &dyn Ports = local;
        let up = ports.up("c").await.map_err(|error| error.to_string());
        let down = ports.down().await.map_err(|error| error.to_string());
        (up, down)
    });
    assert_eq!(asked, Some((Ok(()), Ok(()))));
    let asked = kept
        .asked
        .lock()
        .map(|asked| asked.clone())
        .unwrap_or_default();
    let files: Vec<(&str, &[String])> = asked
        .iter()
        .map(|(what, question)| (what.as_str(), question.files.as_slice()))
        .collect();
    let a = ["a/compose.yaml".to_owned()];
    assert_eq!(files, [("up", &a[..]), ("down", &a[..])]);
}
