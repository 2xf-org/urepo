//! A host task that runs on another platform in continuous integration:
//! the planner and the trusted lookups key it for the platform of its
//! runner, and a laptop asks for its own alone.

use std::path::Path;

use urepo_old_core::ci::TrustedRecords;
use urepo_old_core::model::{Commit, ProjectName};
use urepo_old_core::release::Trusted;
use urepo_old_core::run::{TaskRunRequest, TaskState, Unobserved};
use urepo_old_core::{ExitStatus, Fault};
use urepo_sys::sim::World;
use urepo_sys::{Architecture, OperatingSystem, Platform};

use crate::support::loaded::Loaded;
use crate::support::session;
use crate::support::store::{self, Job};
use crate::support::workflow::{self, Commits, HEAD};
use crate::support::world::{self, ROOT};

/// The archive hash of Node for macOS on ARM, and for Linux on x86.
const MACOS_HASH: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const LINUX_HASH: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";

/// The desktop application, built on macOS with Node, which the lock pins
/// for two platforms only.
fn desktop() -> [(&'static str, String); 3] {
    [
        (
            "apps/desktop/urepo.toml",
            r#"[project]
name = "desktop"

[tools]
node = "24.18.0"

[task.build]
run    = "fake desktop-build in=app.txt"
runner = "macos-latest"
"#
            .to_owned(),
        ),
        ("apps/desktop/app.txt", "app\n".to_owned()),
        (
            ".urepo/urepo.lock",
            format!(
                r#"v = 1

[tools.node."24.18.0".linux-x86_64]
url  = "https://example.test/node-linux.tar.xz"
hash = "sha256:{LINUX_HASH}"

[tools.node."24.18.0".macos-aarch64]
url  = "https://example.test/node-macos.tar.xz"
hash = "sha256:{MACOS_HASH}"
"#
            ),
        ),
    ]
}

/// A machine on `platform` with the desktop application and its Node
/// installed.
fn machine(seed: u64, branch: Job, platform: Platform, hash: &str) -> World {
    let files = desktop();
    let changes: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, text)| (*path, text.as_str()))
        .collect();
    let mut commits = Commits::new();
    commits.insert(HEAD.to_owned(), workflow::tree(&changes));
    let mut world = workflow::machine_with(seed, branch, commits);
    world.set_platform(platform);
    world::write(&mut world, &changes);
    world
        .files_mut()
        .create_folder(format!("/home/user/.urepo/tools/node-24.18.0-{hash}"));
    world
}

const MACOS: Platform = Platform {
    operating_system: OperatingSystem::Macos,
    architecture: Architecture::Aarch64,
};

const LINUX: Platform = Platform {
    operating_system: OperatingSystem::Linux,
    architecture: Architecture::X86_64,
};

/// A Linux machine on the main branch whose bucket holds what a macOS job
/// recorded for the desktop application.
fn linux_after_macos(seed: u64) -> World {
    let mut macos = machine(seed, Job::Main, MACOS, MACOS_HASH);
    let view =
        world::finished(macos.run(async |sys| workflow::run(sys, "macos-latest", "desktop").await));
    assert_eq!(view.run.tasks[0].state, TaskState::Ran);
    let mut linux = machine(seed + 1, Job::Main, LINUX, LINUX_HASH);
    store::carry(&mut macos, &mut linux);
    linux
}

#[test]
fn a_task_recorded_on_macos_is_tested_for_a_reconciler_on_linux() {
    let mut world = linux_after_macos(1);
    let tested = world.run(async |sys| {
        let session = session::empty(sys);
        let records = TrustedRecords::new(&session).expect("the workspace loads");
        let project: ProjectName = "desktop".parse().expect("a project name");
        let head: Commit = HEAD.parse().expect("a commit");
        records.tested(sys, &project, &head).await
    });
    assert_eq!(
        tested
            .finished()
            .expect("not killed")
            .expect("the records can be read"),
        Some(true)
    );
}

/// The planner on Linux plans no job for it, and a lock that pins Node for
/// two platforms only is no error.
#[test]
fn the_planner_on_linux_plans_no_job_for_a_task_recorded_on_macos() {
    let mut world = linux_after_macos(2);
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert!(
        view.jobs.iter().all(|job| job.runner != "macos-latest"),
        "{:?}",
        view.jobs
    );
    assert!(
        !view.jobs.is_empty(),
        "the other projects were never recorded"
    );
}

/// A laptop on Linux still asks for its own platform: the record from macOS
/// does not make the task current there.
#[test]
fn a_laptop_on_linux_still_runs_a_task_recorded_on_macos() {
    let mut world = linux_after_macos(3);
    world.set_variable("GITHUB_ACTIONS", "");
    let view = world::finished(world.run(async |sys| {
        let loaded = Loaded::new(sys, Vec::new()).await?;
        let store = loaded.store(sys)?;
        loaded
            .scheduler(&store)
            .task_run(
                sys,
                "build",
                Some("desktop"),
                Path::new(ROOT),
                &TaskRunRequest::default(),
                &Unobserved,
            )
            .await
    }));
    assert_eq!(view.tasks[0].state, TaskState::Ran);
}

/// A lock that pins Node for no platform leaves the planner with keys it
/// cannot compute: the error names each such task and what to run, and is
/// the configuration's fault.
#[test]
fn the_planner_names_every_task_whose_tool_is_locked_for_no_platform() {
    let mut world = machine(4, Job::Main, LINUX, LINUX_HASH);
    world
        .files_mut()
        .write(format!("{ROOT}/.urepo/urepo.lock"), "v = 1\n");
    let outcome = world.run(async |sys| workflow::jobs(sys).await);
    let error = match outcome.finished().expect("not killed") {
        Ok(view) => panic!("the planner planned {:?}", view.jobs),
        Err(error) => error,
    };
    let message = error.to_string();
    assert!(message.contains("desktop:build"), "{message}");
    assert!(message.contains("node 24.18.0"), "{message}");
    assert!(message.contains("run `urepo tool lock`"), "{message}");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
}

/// A job on a machine of another platform than its tasks are keyed for
/// would record keys the planner never asks for, so it is refused.
#[test]
fn a_job_on_another_platform_than_its_runner_names_is_refused() {
    let mut world = machine(5, Job::Main, LINUX, LINUX_HASH);
    let outcome = world.run(async |sys| workflow::run(sys, "macos-latest", "desktop").await);
    let error = outcome
        .finished()
        .expect("not killed")
        .expect_err("the machine is Linux");
    assert_eq!(
        error.to_string(),
        "desktop:build is keyed for macos-aarch64, and this runner is linux-x86_64: set `platform` beside its `runner` to linux-x86_64"
    );
}

/// A runner label GitHub does not host names no platform. The error names
/// every task on such a label, not only the first.
#[test]
fn a_self_hosted_runner_needs_a_platform() {
    let mut world = machine(6, Job::Main, LINUX, LINUX_HASH);
    world::write(
        &mut world,
        &[(
            "apps/desktop/urepo.toml",
            "[project]\nname = \"desktop\"\n\n\
             [task.build]\nrun    = \"fake desktop-build in=app.txt\"\nrunner = \"mac-mini\"\n\n\
             [task.test]\nrun    = \"fake desktop-test in=app.txt\"\nrunner = \"mac-studio\"\n",
        )],
    );
    let outcome = world.run(async |sys| workflow::jobs(sys).await);
    let error = outcome
        .finished()
        .expect("not killed")
        .expect_err("mac-mini names no platform");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert_eq!(
        error.to_string(),
        "no platform is known for the runner of desktop:build (`mac-mini`) and desktop:test \
         (`mac-studio`): declare it once in the root file, such as `[runner.mac-mini]` with \
         `platform = \"linux-x86_64\"`, or set `platform` beside the task's `runner`"
    );
}

/// A `[runner.<label>]` table of the root file gives its label a platform,
/// for a task's `runner` and for `[workspace] runner` alike.
#[test]
fn a_runner_table_names_the_platform_of_its_label() {
    let mut world = machine(7, Job::Main, MACOS, MACOS_HASH);
    let (_, cloud_root) = workflow::CLOUD[0];
    let root = format!(
        "{}\n[runner.mac-mini]\nplatform = \"macos-aarch64\"\n",
        cloud_root.replace(
            "urepo = \"0.1.0\"\n",
            "urepo = \"0.1.0\"\nrunner = \"mac-mini\"\n"
        )
    );
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", &root),
            (
                "apps/desktop/urepo.toml",
                "[project]\nname = \"desktop\"\n\n[tools]\nnode = \"24.18.0\"\n\n\
                 [task.build]\nrun    = \"fake desktop-build in=app.txt\"\nrunner = \"mac-mini\"\n",
            ),
        ],
    );
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    let runner_of = |group: &str| {
        view.jobs
            .iter()
            .find(|job| job.group == group)
            .unwrap_or_else(|| panic!("{group} has a job: {:?}", view.jobs))
            .runner
            .clone()
    };
    assert_eq!(runner_of("desktop"), "mac-mini");
    assert_eq!(
        runner_of("core"),
        "mac-mini",
        "[workspace] runner names the label"
    );

    let ran =
        world::finished(world.run(async |sys| workflow::run(sys, "mac-mini", "desktop").await));
    assert_eq!(ran.run.tasks[0].state, TaskState::Ran);
}
