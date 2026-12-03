//! The fixture workspace, a fake driver, and the block of a worktree.

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use urepo_core::config::Configuration;
use urepo_core::extension::Registry;
use urepo_core::graph::Graph;
use urepo_core::model::ExtensionName;
use urepo_core::stack::{
    DriverError, StackAction, StackDriver, StackObserver, StackService, StackSpec, Volumes,
};
use urepo_sys::sim::World;
use urepo_sys::{BoxFuture, Chunk, Sys};

use super::extension::FakeExtension;

pub(crate) const HOME: &str = "/home/user";

/// The shape of the specification's examples: Portal with two projects under
/// it, Hub required by one of them through a project that has no stack,
/// and a project that nothing reaches.
///
/// ```text
/// portal          stack, port web
/// portal/web      stack, requires portal/shared
/// portal/shared   no stack, requires hub/api
/// hub/api         stack, ports api and metrics, requires hub/db
/// hub/db          stack, port db
/// other           stack, port other
/// ```
pub(crate) const PROJECTS: [(&str, &str); 6] = [
    ("portal", "[stack]\nports = [\"web\"]\n"),
    (
        "portal/web",
        "[project]\nrequires = [\"portal/shared\"]\n[stack]\n",
    ),
    ("portal/shared", "[project]\nrequires = [\"hub/api\"]\n"),
    (
        "hub/api",
        "[project]\nrequires = [\"hub/db\"]\n[stack]\nports = [\"api\"]\n",
    ),
    ("hub/db", "[stack]\nports = [\"db\"]\n"),
    ("other", "[stack]\nports = [\"other\"]\n"),
];

pub(crate) fn name(text: &str) -> ExtensionName {
    text.parse().expect("a valid extension name")
}

/// Writes a workspace at `root` with the given projects, and `extensions`
/// in its root file.
pub(crate) fn write_workspace(
    world: &mut World,
    root: &str,
    extensions: &str,
    projects: &[(&str, &str)],
) {
    let files = world.files_mut();
    files.write(
        format!("{root}/.urepo/urepo.toml"),
        format!("[workspace]\nname = \"cloud\"\nurepo = \"0.1.0\"\nextensions = {extensions}\n"),
    );
    for (folder, file) in projects {
        let file = if file.contains("[project]") {
            (*file).to_owned()
        } else {
            format!("[project]\n{file}")
        };
        files.write(format!("{root}/{folder}/urepo.toml"), file);
    }
}

/// Loads the graph of the workspace at `root`.
pub(crate) fn load(world: &mut World, root: &str) -> Graph {
    let extensions = [name("compose")];
    let registry = Registry::new(
        &extensions,
        // Stacks need only the name of the extension the root file enables.
        vec![FakeExtension::new("compose").boxed()],
    );
    let registry = registry.expect("the extension is available");
    world
        .run(async |sys| {
            let configuration = Configuration::load(sys, Path::new(root), &extensions)
                .expect("the workspace is valid");
            Graph::load(sys, &configuration, &registry).await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the graph resolves")
}

/// A world with a home folder and the fixture at each of `roots`.
pub(crate) fn world(seed: u64, roots: &[&str]) -> World {
    let mut world = World::new(seed);
    world.set_home_folder(HOME);
    for root in roots {
        write_workspace(&mut world, root, "[\"compose\"]", &PROJECTS);
    }
    world
}

/// A driver that records each call and what the stacks were given, waits a
/// little as a process would, and fails a call that covers one project on
/// request.
#[derive(Default)]
pub(crate) struct FakeDriver {
    pub(crate) calls: Mutex<Vec<String>>,
    pub(crate) specs: Mutex<Vec<StackSpec>>,
    pub(crate) failing: Option<&'static str>,
    /// What a listing that covers `hub/db` returns.
    pub(crate) services: Vec<StackService>,
}

impl FakeDriver {
    pub(crate) fn failing(project: &'static str) -> Self {
        Self {
            failing: Some(project),
            ..Self::default()
        }
    }

    pub(crate) fn calls(&self) -> Vec<String> {
        self.calls
            .lock()
            .expect("no test panics while holding the lock")
            .clone()
    }

    fn record(&self, action: &str, stack: &StackSpec) {
        let projects: Vec<String> = stack.projects.iter().map(ToString::to_string).collect();
        let call = format!("{action} {}", projects.join(" "));
        self.calls
            .lock()
            .expect("no test panics while holding the lock")
            .push(call);
        self.specs
            .lock()
            .expect("no test panics while holding the lock")
            .push(stack.clone());
    }
}

impl FakeDriver {
    /// Keeps what a call that is not a step of `calls` was given.
    fn note(&self, stack: &StackSpec) {
        self.specs
            .lock()
            .expect("no test panics while holding the lock")
            .push(stack.clone());
    }

    fn covers_failing(&self, stack: &StackSpec) -> bool {
        self.failing
            .is_some_and(|failing| stack.projects.iter().any(|name| name.as_str() == failing))
    }
}

impl StackDriver for FakeDriver {
    fn command(&self, stack: &StackSpec, action: StackAction) -> Vec<String> {
        let action = match action {
            StackAction::Up => "up".to_owned(),
            StackAction::Down(Volumes::Keep) => "down".to_owned(),
            StackAction::Down(Volumes::DeleteConfirmed) => "down --volumes".to_owned(),
            StackAction::Follow => "logs".to_owned(),
        };
        vec!["fake".to_owned(), action, stack.name.clone()]
    }

    fn up<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<(), DriverError>> {
        Box::pin(async move {
            self.record("up", stack);
            sys.sleep(Duration::from_millis(5)).await;
            if self.covers_failing(stack) {
                return Err(DriverError::Exited {
                    command: self.command(stack, StackAction::Up).join(" "),
                    status: Some(1),
                    output: "service db is unhealthy".to_owned(),
                });
            }
            Ok(())
        })
    }

    fn down<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
        volumes: Volumes,
    ) -> BoxFuture<'call, Result<(), DriverError>> {
        Box::pin(async move {
            let label = match volumes {
                Volumes::Keep => "down",
                Volumes::DeleteConfirmed => "down --volumes",
            };
            self.record(label, stack);
            sys.sleep(Duration::from_millis(1)).await;
            Ok(())
        })
    }

    fn services<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
    ) -> BoxFuture<'call, Result<Vec<StackService>, DriverError>> {
        Box::pin(async move {
            self.note(stack);
            sys.sleep(Duration::from_millis(1)).await;
            let running = stack.projects.iter().any(|name| name.as_str() == "hub/db");
            Ok(if running {
                self.services.clone()
            } else {
                Vec::new()
            })
        })
    }

    fn follow<'call>(
        &'call self,
        sys: &'call dyn Sys,
        stack: &'call StackSpec,
        sink: &'call (dyn Fn(Chunk) + Send + Sync),
    ) -> BoxFuture<'call, Result<(), DriverError>> {
        Box::pin(async move {
            self.note(stack);
            for line in ["starting\n", "ready\n"] {
                sys.sleep(Duration::from_millis(1)).await;
                sink(Chunk {
                    stream: urepo_sys::Stream::Out,
                    bytes: format!("{}: {line}", stack.name).into_bytes(),
                });
            }
            if self.covers_failing(stack) {
                return Err(DriverError::Exited {
                    command: self.command(stack, StackAction::Follow).join(" "),
                    status: Some(1),
                    output: "no such service".to_owned(),
                });
            }
            Ok(())
        })
    }
}

/// An observer that keeps what it is given.
#[derive(Default)]
pub(crate) struct Collected {
    pub(crate) lines: Mutex<Vec<String>>,
}

impl StackObserver for Collected {
    fn output(&self, chunk: Chunk) {
        let text = String::from_utf8_lossy(&chunk.bytes).into_owned();
        self.lines
            .lock()
            .expect("no test panics while holding the lock")
            .push(text);
    }
}

/// The first port of the block the worktree at `root` has: the one its
/// worktree hash picks among the 199 blocks of 64 ports from 20000.
pub(crate) fn first_port(root: &str) -> u16 {
    let identifier = &blake3::hash(root.as_bytes()).to_hex()[..8];
    let hash = u32::from_str_radix(identifier, 16).expect("hexadecimal digits");
    20_000 + u16::try_from(hash % 199).expect("below 199") * 64
}
