//! The `cloud` fixture of the graph's tests and the extensions that
//! discover its projects.
//!
//! Each fake reads one manifest at the workspace root in a line format of its
//! own, `<folder>: <folder> <folder>`, where the folders after the colon are
//! the projects the first depends on. `js` reads its manifest through a
//! process, as a package manager would, so a run that asks it spawns one.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use urepo_core::Error;
use urepo_core::config::{Configuration, TaskTable};
use urepo_core::extension::{
    DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, ExtensionError, MessageVersion,
    Question, Registry, Reply, TasksAnswer, TasksRequest,
};
use urepo_core::graph::Graph;
use urepo_core::model::{ExtensionName, TaskName};
use urepo_sys::sim::{Behaviour, Outcome, World};
use urepo_sys::{Command, Sys};

use super::extension::FakeExtension;
use super::world::{ROOT, write};

/// One task a fake supplies to every project it detects.
#[derive(Clone, Copy)]
pub(crate) struct FakeTask {
    pub(crate) name: &'static str,
    pub(crate) run: &'static str,
    pub(crate) after: &'static [&'static str],
}

/// An extension that reads its manifest, or asks a process for it, and
/// counts how often it was asked.
pub(crate) struct ManifestExtension {
    name: ExtensionName,
    schema: u32,
    manifest: &'static str,
    spawns: bool,
    tasks: &'static [FakeTask],
    asked: Arc<AtomicUsize>,
}

impl ManifestExtension {
    fn read_manifest(&self, sys: &dyn Sys) -> Result<Option<String>, ExtensionError> {
        let path = Path::new(ROOT).join(self.manifest);
        match sys.read(&path) {
            Ok(bytes) => Ok(Some(String::from_utf8(bytes).expect("a fixture is text"))),
            Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(self.failed(error.to_string())),
        }
    }

    async fn query(&self, sys: &dyn Sys) -> Result<Option<String>, ExtensionError> {
        let command = Command::shell(&format!("{} query", self.name), PathBuf::from(ROOT));
        let mut child = sys
            .spawn(command)
            .map_err(|error| self.failed(error.to_string()))?;
        let finished = child
            .finish()
            .await
            .map_err(|error| self.failed(error.to_string()))?;
        let text = finished.interleaved();
        if !finished.exit.success() {
            return Err(self.failed("the query failed".to_owned()));
        }
        Ok((!text.is_empty()).then(|| String::from_utf8(text).expect("a fixture is text")))
    }

    fn failed(&self, reason: String) -> ExtensionError {
        ExtensionError::Failed {
            extension: self.name.clone(),
            question: Question::Discover,
            reason,
        }
    }
}

impl Extension for ManifestExtension {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        self.schema
    }

    fn discover<'call>(
        &'call self,
        sys: &'call dyn Sys,
        _: &'call DiscoverRequest,
    ) -> Reply<'call, DiscoverAnswer> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let text = if self.spawns {
                self.query(sys).await?
            } else {
                self.read_manifest(sys)?
            };
            let projects = text
                .unwrap_or_default()
                .lines()
                .filter_map(|line| line.split_once(':'))
                .map(|(path, depends)| DiscoveredProject {
                    path: path.trim().to_owned(),
                    depends: depends.split_whitespace().map(str::to_owned).collect(),
                    after: Vec::new(),
                })
                .collect();
            Ok(Some(DiscoverAnswer {
                v: MessageVersion,
                read: vec![self.manifest.to_owned()],
                projects,
            }))
        })
    }

    fn tasks<'call>(
        &'call self,
        _: &'call dyn Sys,
        _: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        Box::pin(async move {
            self.asked.fetch_add(1, Ordering::SeqCst);
            let tasks: BTreeMap<TaskName, TaskTable> = self
                .tasks
                .iter()
                .map(|task| {
                    let table = TaskTable {
                        run: vec![task.run.to_owned()],
                        description: Some(format!("{} {}", self.name, task.name)),
                        after: Some(
                            task.after
                                .iter()
                                .map(|text| text.parse().expect("the fixture is valid"))
                                .collect(),
                        ),
                        ..TaskTable::default()
                    };
                    (task.name.parse().expect("the fixture is valid"), table)
                })
                .collect();
            Ok(Some(TasksAnswer {
                v: MessageVersion,
                tasks,
            }))
        })
    }
}

/// The extensions of the fixtures, with counters that outlive each run.
#[derive(Clone)]
pub(crate) struct Fakes {
    /// How many questions each extension was asked, across runs.
    pub(crate) asked: BTreeMap<&'static str, Arc<AtomicUsize>>,
    /// The key schema of `cargo`.
    pub(crate) cargo_schema: u32,
    /// The names the root file enables, in order.
    pub(crate) enabled: Vec<&'static str>,
}

const CARGO_TASKS: &[FakeTask] = &[
    FakeTask {
        name: "build",
        run: "cargo build",
        after: &[],
    },
    FakeTask {
        name: "test",
        run: "cargo test",
        after: &["build"],
    },
    FakeTask {
        name: "lint",
        run: "cargo clippy",
        after: &[],
    },
];
const UV_TASKS: &[FakeTask] = &[
    FakeTask {
        name: "test",
        run: "uv run pytest",
        after: &[],
    },
    FakeTask {
        name: "lint",
        run: "uv run ruff check",
        after: &[],
    },
];
const NPM_TASKS: &[FakeTask] = &[
    FakeTask {
        name: "build",
        run: "npm run build",
        after: &["^build"],
    },
    FakeTask {
        name: "test",
        run: "npm run test",
        after: &["build"],
    },
];

impl Fakes {
    /// The extensions of the `cloud` fixture: `cargo`, `uv`, `js` and the
    /// local `cmake`.
    pub(crate) fn new() -> Self {
        let asked = ["cargo", "uv", "js", "cmake"]
            .into_iter()
            .map(|name| (name, Arc::new(AtomicUsize::new(0))))
            .collect();
        Self {
            asked,
            cargo_schema: 1,
            enabled: vec!["cargo", "uv", "js", "cmake"],
        }
    }

    /// How many questions `name` was asked so far.
    pub(crate) fn count(&self, name: &str) -> usize {
        self.asked[name].load(Ordering::SeqCst)
    }

    /// How many questions every extension was asked so far.
    pub(crate) fn total(&self) -> usize {
        self.asked
            .values()
            .map(|count| count.load(Ordering::SeqCst))
            .sum()
    }

    /// The names of the built-in extensions, for `Configuration::load`.
    pub(crate) fn builtins() -> Vec<ExtensionName> {
        ["cargo", "uv", "js"]
            .into_iter()
            .map(|name| name.parse().expect("the fixture is valid"))
            .collect()
    }

    /// The registry of the enabled extensions.
    pub(crate) fn registry(&self) -> Registry {
        let fake = |name: &str, manifest, spawns, tasks, schema| -> Box<dyn Extension> {
            Box::new(ManifestExtension {
                name: name.parse().expect("the fixture is valid"),
                schema,
                manifest,
                spawns,
                tasks,
                asked: Arc::clone(&self.asked[name]),
            })
        };
        let available = vec![
            fake("cargo", "Cargo.toml", false, CARGO_TASKS, self.cargo_schema),
            fake("uv", "pyproject.toml", false, UV_TASKS, 1),
            fake("js", "package.json", true, NPM_TASKS, 1),
            // A local extension as `urepo-ext` builds it answers nothing
            // itself: its file's `[detect]` and `[task.N]` tables are the graph's.
            FakeExtension::new("cmake")
                .counted(&self.asked["cmake"])
                .boxed(),
        ];
        let enabled: Vec<ExtensionName> = self
            .enabled
            .iter()
            .map(|name| name.parse().expect("the fixture is valid"))
            .collect();
        Registry::new(&enabled, available).expect("the fixture is valid")
    }
}

/// Makes `js query` print the root `package.json`, as the fake `js` extension reads it.
pub(crate) fn serve_js(world: &mut World) {
    world.process(|invocation| {
        (invocation.script() == Some("js query")).then(|| {
            let manifest = invocation.read("/work/package.json").unwrap_or_default();
            Behaviour::exit(0).stdout(manifest.to_vec())
        })
    });
}

/// The root file of every fixture, enabling `extensions`.
pub(crate) fn root_file(extensions: &[&str]) -> String {
    let names: Vec<String> = extensions
        .iter()
        .map(|name| format!("\"{name}\""))
        .collect();
    format!(
        r#"[workspace]
name       = "cloud"
urepo    = "0.1.0"
extensions = [{}]
roots      = ["apps/service", "apps/misc", "packages"]

[tools]
python = "3.11.14"
node   = "24.18.0"

[environment.dev]
source = "main"
auto   = true

[environment.qa]
after = "dev"

[environment.prod]
after     = "qa"
approvals = 1
approvers = ["felipe"]
"#,
        names.join(", ")
    )
}

/// The `cloud` fixture: a dozen projects modelled on the specification's
/// examples, with roots, nesting, manifest edges, explicit `depends`,
/// explicit and inferred tasks, a removed task, and ignored folders.
pub(crate) fn cloud(world: &mut World) {
    serve_js(world);
    let root = root_file(&["cargo", "uv", "js", "cmake"]);
    write(world, &[(".urepo/urepo.toml", &root)]);
    write(
        world,
        &[
            (".gitignore", "build/\nnode_modules\n"),
            (
                ".urepo/extensions/cmake.toml",
                r#"[extension]
name   = "cmake"
schema = 1

[detect]
file = "CMakeLists.txt"

[task.build]
run         = ["cmake -B build -S .", "cmake --build build"]
description = "Build with CMake"
"#,
            ),
            (
                "Cargo.toml",
                "packages/core: packages/proto\npackages/proto:\n",
            ),
            (
                "pyproject.toml",
                "apps/service/hub: packages/core\napps/service/hub/api: apps/service/hub\napps/service/hub/worker: apps/service/hub/api\n",
            ),
            (
                "package.json",
                "apps/service/portal: packages/ui apps/service/hub/api/client\npackages/ui:\napps/service/hub/api/client:\n",
            ),
            (
                "packages/core/urepo.toml",
                r#"[task.pyext]
run         = "maturin develop"
description = "Build the Python extension"
after       = ["build"]

[task.lint]
run = "cargo clippy -- -D warnings"

[task.format]
run = "cargo fmt"
"#,
            ),
            (
                "apps/service/hub/api/urepo.toml",
                r#"[project]
name     = "hub/api"
depends  = ["core"]
requires = ["hub/db"]

[tools]
python = "3.13.2"

[env]
HUB_ENVIRONMENT = "test"

[task.test]
run    = "node tools/testing/python.mjs hub-api"
after  = ["core:pyext"]
inputs = [".", "^", "!docs/**"]
pass   = ["CI"]
runner = "linux-8cpu"

[task.seed]
run     = "python tools/seed.py"
cache   = false
confirm = "Deletes and refills the local database"

[task.lint]
run = "ruff check"

[stack]
compose = "compose.yaml"
ports   = ["api", "db"]

[release.prod]
apply     = "tools/release/deploy {project} {commit}"
before    = ["hub/api:seed"]
finally   = []
approvals = 1
"#,
            ),
            (
                "apps/service/hub/urepo.toml",
                "[task.lint]\nrun = \"ruff check .\"\n\n[task.test]\nrun = \"pytest\"\nafter = [\"^build\"]\n",
            ),
            ("apps/service/hub/worker/urepo.toml", "task.lint = false\n"),
            (
                "apps/service/hub/db/urepo.toml",
                "[project]\n\n[task.migrate]\nrun = \"alembic upgrade head\"\nafter = [\"^build\"]\n\n[stack]\n",
            ),
            (
                "apps/misc/docs/urepo.toml",
                "[project]\ndepends = [\"ui\"]\n\n[task.build]\nrun = \"mkdocs build\"\nafter = [\"^build\"]\n",
            ),
            (
                "packages/legacy/urepo.toml",
                "[project]\nname = \"legacy\"\n",
            ),
            ("tools/sim/CMakeLists.txt", "project(sim)\n"),
            ("tools/sim/src/main.cc", "int main() {}\n"),
            ("apps/service/portal/src/index.ts", "export {};\n"),
            (
                "apps/service/portal/node_modules/left-pad/CMakeLists.txt",
                "project(ignored)\n",
            ),
            ("build/out/urepo.toml", "[project]\nname = \"ignored\"\n"),
            (".git/urepo.toml", "[project]\nname = \"git\"\n"),
        ],
    );
}

/// Loads the configuration and the graph of the world's workspace.
pub(crate) fn load(world: &mut World, fakes: &Fakes) -> Outcome<Result<Graph, Error>> {
    let fakes = fakes.clone();
    world.run(async move |sys| {
        let configuration = Configuration::load(sys, Path::new(ROOT), &Fakes::builtins())?;
        Graph::load(sys, &configuration, &fakes.registry()).await
    })
}

/// Loads the graph of the world's workspace, which must succeed.
pub(crate) fn graph(world: &mut World, fakes: &Fakes) -> Graph {
    match load(world, fakes) {
        Outcome::Finished(Ok(graph)) => graph,
        Outcome::Finished(Err(error)) => panic!("the graph does not load: {error}"),
        Outcome::Killed => panic!("the run was killed"),
    }
}

/// The error loading the graph ends with.
pub(crate) fn error(world: &mut World, fakes: &Fakes) -> Error {
    match load(world, fakes) {
        Outcome::Finished(Err(error)) => error,
        Outcome::Finished(Ok(_)) => panic!("the graph loads"),
        Outcome::Killed => panic!("the run was killed"),
    }
}
