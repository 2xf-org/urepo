//! The `atlas` workspace: one fixture whose tasks between them assemble a
//! key document in every way §4.4 and Table 2 allow, the scripted processes
//! that run them, and the extension that supplies one of them.
//!
//! ```text
//! atlas        (root)          lint: inputs a glob of an executable script
//! core         packages/core   build: `.` minus `!docs/**`, outputs not ignored
//!                              test: after build (out:), pass, secrets, env clash
//!                              check: platform any, no outputs
//! core/plugin  packages/core/plugin   test: a nested project
//! hub          apps/hub        build: `.` and `^`, after ^build
//!                              notify: cache = false
//!                              verify: after core:check (key:) and notify (nothing)
//! py           tools/py        test, fmt (platform any): python locked
//! web          apps/web        bundle: node not locked, so no key
//! api          apps/api        image-api builds the image `api`; test uses it
//! tools/gen    tools/gen       generate: supplied by the extension `schema`
//! ```
//!
//! Every task runs the `fake` script of [`super::process`].

use std::path::Path;
use std::sync::{Arc, Mutex};

use urepo_core::Error;
use urepo_core::extension::Extension;
use urepo_core::run::{TaskRunRequest, TaskRunView, Unobserved};
use urepo_core::tool::Catalog;
use urepo_sys::sim::World;
use urepo_sys::{Architecture, OperatingSystem, Platform, Sys};

use super::extension::FakeExtension;
use super::loaded::Loaded;
use super::process::{self, Started};
use super::world::{self, ROOT};

/// Linux on x86-64, the platform of every case unless it says otherwise.
pub(crate) const LINUX: Platform = Platform {
    operating_system: OperatingSystem::Linux,
    architecture: Architecture::X86_64,
};

/// macOS on arm64, the second platform of the key table.
pub(crate) const MACOS: Platform = Platform {
    operating_system: OperatingSystem::Macos,
    architecture: Architecture::Aarch64,
};

/// The files of the workspace, relative to the root.
pub(crate) const ATLAS: [(&str, &str); 22] = [
    (
        ".urepo/urepo.toml",
        r#"[workspace]
name       = "atlas"
urepo    = "0.1.0"
extensions = ["schema"]

[env]
SHARED = "workspace"
REGION = "workspace"

[task.lint]
run    = "fake atlas-lint in=scripts/check.sh"
inputs = ["scripts/**"]
"#,
    ),
    (".gitignore", "*.log\n"),
    ("scripts/check.sh", "#!/bin/sh\nset -eu\n"),
    (
        "packages/core/urepo.toml",
        r#"[project]
name = "core"

[env]
REGION = "core"
LEVEL  = "debug"

[task.build]
run     = "fake core-build in=src/lib.txt out=dist/core.txt strip"
inputs  = [".", "!docs/**"]
outputs = ["dist/core.txt"]

[task.test]
run     = "fake core-test in=dist/core.txt echo=DEPLOY_REGION"
after   = ["build"]
pass    = ["DEPLOY_REGION", "UNSET_VARIABLE"]
secrets = ["API_TOKEN"]

[task.check]
run      = "fake core-check in=src/lib.txt"
inputs   = ["src/**"]
platform = "any"
"#,
    ),
    ("packages/core/src/lib.txt", "# core\nfn core\n"),
    ("packages/core/docs/guide.md", "# Guide\n"),
    ("packages/core/debug.log", "ignored by git\n"),
    (
        "packages/core/plugin/urepo.toml",
        r#"[project]
name = "core/plugin"

[task.test]
run = "fake plugin-test in=plugin.txt"
"#,
    ),
    ("packages/core/plugin/plugin.txt", "fn plugin\n"),
    (
        "apps/hub/urepo.toml",
        r#"[project]
name    = "hub"
depends = ["core"]

[task.build]
run     = "fake hub-build in=main.txt in=../../packages/core/dist/core.txt out=dist/hub.txt"
after   = ["^build"]
inputs  = [".", "^"]
outputs = ["dist/hub.txt"]

[task.notify]
run   = "fake hub-notify"
cache = false

[task.verify]
run      = "fake hub-verify"
after    = ["core:check", "notify"]
inputs   = []
platform = "any"
"#,
    ),
    ("apps/hub/main.txt", "fn hub\n"),
    (
        "tools/py/urepo.toml",
        r#"[project]
name = "py"

[tools]
python = "3.13.2"

[task.test]
run    = "fake py-test in=test.py"
inputs = ["test.py"]

[task.fmt]
run      = "fake py-fmt in=test.py"
inputs   = ["test.py"]
platform = "any"
"#,
    ),
    ("tools/py/test.py", "assert True\n"),
    (
        "apps/web/urepo.toml",
        r#"[project]
name = "web"

[tools]
node = "24.18.0"

[task.bundle]
run = "fake web-bundle"
"#,
    ),
    (
        "apps/api/urepo.toml",
        r#"[project]
name = "api"

[image.api]
dockerfile = "Dockerfile"

[task.image-api]
run    = "fake image-api in=Dockerfile"
inputs = ["Dockerfile"]

[task.test]
run    = "fake api-test in=tests.txt"
inputs = ["tests.txt"]
images = ["api"]
"#,
    ),
    ("apps/api/Dockerfile", "FROM base@sha256:1\n"),
    ("apps/api/tests.txt", "test one\n"),
    ("tools/gen/schema.txt", "message Hello {}\n"),
    ("schema.lock", "locked one\n"),
    ("README.md", "# atlas\n"),
    ("scripts/notes.txt", "notes\n"),
    ("packages/core/run.sh", "#!/bin/sh\n"),
];

/// The files whose executable bit is set.
const EXECUTABLE: [&str; 2] = ["scripts/check.sh", "packages/core/run.sh"];

/// The task names `run` runs one after the other: every task but `web:bundle`,
/// whose tool is not locked.
pub(crate) const RUNS: [&str; 8] = [
    "build", "test", "check", "notify", "verify", "lint", "fmt", "generate",
];

/// Every task of the workspace, in the order the key table prints them.
pub(crate) const TASKS: [&str; 14] = [
    "atlas:lint",
    "core:build",
    "core:test",
    "core:check",
    "core/plugin:test",
    "hub:build",
    "hub:notify",
    "hub:verify",
    "py:test",
    "py:fmt",
    "web:bundle",
    "api:image-api",
    "api:test",
    "tools/gen:generate",
];

/// The variables of the caller's environment.
pub(crate) const VARIABLES: [(&str, &str); 6] = [
    ("DEPLOY_REGION", "eu-west-1"),
    ("API_TOKEN", "token-value"),
    ("HOME", "/home/user"),
    ("TMPDIR", "/tmp"),
    ("LANG", "en_US.UTF-8"),
    ("TERM", "xterm-256color"),
];

/// The hash the lock file records for `python 3.13.2` on each platform.
fn python_hash(platform: Platform) -> String {
    let digit = if platform == LINUX { "1" } else { "2" };
    digit.repeat(64)
}

/// The lock file: python locked on both platforms, node not at all.
fn lock_file() -> String {
    let catalog = Catalog::bundled();
    let mut text = "v = 1\n".to_owned();
    for platform in [LINUX, MACOS] {
        let source = catalog
            .source(
                &"python".parse().expect("a tool"),
                &"3.13.2".parse().expect("a version"),
                Some("20250212"),
                platform,
            )
            .expect("the catalog knows python");
        text.push_str(&format!(
            "\n[tools.python.\"3.13.2\".{platform}]\nurl = \"{}\"\ntag = \"20250212\"\nhash = \"sha256:{}\"\n",
            source.url,
            python_hash(platform)
        ));
    }
    text
}

/// A world of `seed` on `platform` with the workspace, its installed tool,
/// the caller's variables and the processes of its tasks; the environment
/// of every task process lands in `started`.
pub(crate) fn world(seed: u64, platform: Platform, started: Arc<Mutex<Vec<Started>>>) -> World {
    let mut world = World::new(seed);
    world.set_platform(platform);
    world::write(&mut world, &ATLAS);
    for path in EXECUTABLE {
        world
            .files_mut()
            .set_executable(Path::new(ROOT).join(path), true);
    }
    world
        .files_mut()
        .write("/work/.urepo/urepo.lock", lock_file());
    world.files_mut().create_folder(format!(
        "/home/user/.urepo/tools/python-3.13.2-{}",
        python_hash(platform)
    ));
    for (name, value) in VARIABLES {
        world.set_variable(name, value);
    }
    process::serve_into(&mut world, started);
    world
}

/// Loads the workspace with the extension `schema` available.
pub(crate) async fn load(sys: &dyn Sys) -> Result<Loaded, Error> {
    Loaded::new(sys, vec![schema()]).await
}

/// The extension `schema`: it finds the project `gen` in `tools/gen`,
/// supplies its task `generate`, and adds the workspace file `schema.lock`
/// and a value to its key.
pub(crate) fn schema() -> Box<dyn Extension> {
    FakeExtension::new("schema")
        .schema(2)
        .discovers(&["tools/gen"])
        .supplies("generate", "fake gen-generate in=schema.txt")
        .adds_inputs("tools/gen", &["schema.lock"], &[("mode", "strict")])
        .boxed()
}

/// Runs `urepo run <task>` over the whole workspace, from the root.
pub(crate) fn run(world: &mut World, task: &str, options: &TaskRunRequest) -> TaskRunView {
    world::finished(world.run(async |sys| {
        let loaded = load(sys).await?;
        let store = loaded.store(sys)?;
        loaded
            .scheduler(&store)
            .task_run(sys, task, None, Path::new(ROOT), options, &Unobserved)
            .await
    }))
}

/// Runs every task of [`RUNS`] in turn.
pub(crate) fn run_all(world: &mut World) -> Vec<TaskRunView> {
    RUNS.iter()
        .map(|task| run(world, task, &TaskRunRequest::default()))
        .collect()
}
