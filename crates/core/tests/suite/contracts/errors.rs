//! `golden/errors.txt`: the sentence and the exit status of one instance of
//! every error variant the core can return. The sentence is what the person
//! reads, and the status (2 for a wrong command or configuration, 4 for a
//! failure of urepo or the world) is a contract per variant (§11).

use std::fmt::Debug;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::str::FromStr;

use urepo_core::ci::CiError;
use urepo_core::config::{ConfigError, FileProblems, Problem, ProblemKind};
use urepo_core::extension::{ExtensionError, Question};
use urepo_core::graph::GraphError;
use urepo_core::import::ImportError;
use urepo_core::init::InitError;
use urepo_core::key::KeyError;
use urepo_core::model::NameError;
use urepo_core::release::ReleaseError;
use urepo_core::stack::{DriverError, StackError};
use urepo_core::store::StoreError;
use urepo_core::tool::ToolError;
use urepo_core::{Error, Fault};

use crate::support::golden;

fn parse<T: FromStr>(text: &str) -> T
where
    T::Err: Debug,
{
    text.parse().expect("the test writes valid values")
}

fn path(text: &str) -> PathBuf {
    PathBuf::from(text)
}

fn world() -> urepo_sys::Error {
    urepo_sys::Error::File {
        action: "read",
        path: path("/work/.urepo/urepo.toml"),
        reason: "permission denied".to_owned(),
    }
}

fn name_error() -> NameError {
    NameError::new(
        "Bad Name",
        "project name",
        "it has capital letters and a space",
    )
}

fn hash(digit: &str) -> String {
    format!("b3:{}", digit.repeat(64))
}

fn problems() -> Vec<Problem> {
    vec![
        Problem {
            line: Some(3),
            kind: ProblemKind::UnknownKey {
                key: "task.build.inptus".to_owned(),
                nearest: Some("inputs".to_owned()),
            },
        },
        Problem {
            line: None,
            kind: ProblemKind::Missing {
                key: "project.name".to_owned(),
            },
        },
    ]
}

/// Every variant, by its folder error and name.
fn every_error() -> Vec<(&'static str, Error)> {
    vec![
        (
            "Sys::NotFound",
            urepo_sys::Error::NotFound {
                path: path("/work/a.txt"),
            }
            .into(),
        ),
        ("Sys::File", world().into()),
        (
            "Sys::Process",
            urepo_sys::Error::Process {
                program: "git".to_owned(),
                reason: "not found".to_owned(),
            }
            .into(),
        ),
        (
            "Sys::Network",
            urepo_sys::Error::Network {
                url: "https://s3.test/bucket".to_owned(),
                reason: "timed out".to_owned(),
            }
            .into(),
        ),
        (
            "Sys::Host",
            urepo_sys::Error::Host {
                reason: "no home folder".to_owned(),
            }
            .into(),
        ),
        ("Ci::NoWritePrefix", CiError::NoWritePrefix.into()),
        ("Ci::NoSharedStore", CiError::NoSharedStore.into()),
        (
            "Ci::RunVariable",
            CiError::RunVariable {
                name: "GITHUB_RUN_ID".to_owned(),
                value: Some("abc".to_owned()),
            }
            .into(),
        ),
        (
            "Ci::RunVariable (unset)",
            CiError::RunVariable {
                name: "GITHUB_RUN_ID".to_owned(),
                value: None,
            }
            .into(),
        ),
        (
            "Ci::JobId",
            CiError::JobId {
                id: "hub".to_owned(),
            }
            .into(),
        ),
        (
            "Ci::UnknownJob",
            CiError::UnknownJob {
                id: "nope+ubuntu-latest".to_owned(),
            }
            .into(),
        ),
        (
            "Ci::Runner",
            CiError::Runner {
                task: parse("hub:test"),
                runner: "linux 8cpu".to_owned(),
            }
            .into(),
        ),
        (
            "Graph::CheckWithoutPeer",
            GraphError::CheckWithoutPeer {
                contract: parse("api"),
                task: parse("a:compat"),
            }
            .into(),
        ),
        (
            "Config::NoWorkspace",
            ConfigError::NoWorkspace {
                start: path("/work/apps"),
            }
            .into(),
        ),
        (
            "Config::OldLayout",
            ConfigError::OldLayout {
                path: path("/work/urepo.toml"),
            }
            .into(),
        ),
        (
            "Config::Read",
            ConfigError::Read {
                path: path("/work/.urepo/urepo.toml"),
                source: world(),
            }
            .into(),
        ),
        (
            "Config::Problems",
            ConfigError::Problems {
                files: vec![FileProblems {
                    path: path("apps/hub/urepo.toml"),
                    problems: problems(),
                }],
            }
            .into(),
        ),
        (
            "Extension::Unavailable",
            ExtensionError::Unavailable {
                name: parse("rails"),
            }
            .into(),
        ),
        (
            "Extension::Failed",
            ExtensionError::Failed {
                extension: parse("cargo"),
                question: Question::Discover,
                reason: "cargo metadata exited with status 101".to_owned(),
            }
            .into(),
        ),
        (
            "Extension::Unstartable",
            ExtensionError::Unstartable {
                extension: parse("rails"),
                question: Question::Tasks,
                command: ".urepo/extensions/rails/run".to_owned(),
                reason: "permission denied".to_owned(),
            }
            .into(),
        ),
        (
            "Extension::Malformed",
            ExtensionError::Malformed {
                extension: parse("rails"),
                question: Question::Inputs,
                reason: "missing field `v`".to_owned(),
            }
            .into(),
        ),
        (
            "Graph::Read",
            GraphError::Read {
                path: path("/work/.urepo/local/graph.json"),
                source: world(),
            }
            .into(),
        ),
        (
            "Graph::Write",
            GraphError::Write {
                path: path("/work/.urepo/local/graph.json"),
                source: world(),
            }
            .into(),
        ),
        (
            "Graph::FolderName",
            GraphError::FolderName {
                folder: "apps/Bad Name".to_owned(),
                source: name_error(),
            }
            .into(),
        ),
        (
            "Graph::DuplicateProject",
            GraphError::DuplicateProject {
                name: parse("hub"),
                first: "apps/hub".to_owned(),
                second: "services/hub".to_owned(),
            }
            .into(),
        ),
        (
            "Graph::UnknownProject",
            GraphError::UnknownProject {
                project: parse("hub"),
                key: "depends",
                name: parse("core"),
            }
            .into(),
        ),
        (
            "Graph::UnknownEdge",
            GraphError::UnknownEdge {
                extension: parse("cargo"),
                project: parse("hub"),
                folder: "crates/gone".to_owned(),
            }
            .into(),
        ),
        (
            "Graph::StrayProjectFile",
            GraphError::StrayProjectFile {
                path: path("apps/hub/urepo.toml"),
            }
            .into(),
        ),
        (
            "Graph::ProjectCycle",
            GraphError::ProjectCycle {
                cycle: vec![parse("a"), parse("b"), parse("a")],
            }
            .into(),
        ),
        (
            "Graph::TaskCycle",
            GraphError::TaskCycle {
                cycle: vec![parse("a:build"), parse("a:test"), parse("a:build")],
            }
            .into(),
        ),
        (
            "Graph::UnknownTask",
            GraphError::UnknownTask {
                referrer: "hub:test".to_owned(),
                key: "after".to_owned(),
                reference: parse("core:bild"),
            }
            .into(),
        ),
        (
            "Graph::DuplicateImage",
            GraphError::DuplicateImage {
                image: parse("api"),
                first: parse("hub"),
                second: parse("portal"),
            }
            .into(),
        ),
        (
            "Graph::UnknownImage",
            GraphError::UnknownImage {
                task: parse("hub:test"),
                image: parse("api"),
            }
            .into(),
        ),
        (
            "Graph::NoImageTask",
            GraphError::NoImageTask {
                image: parse("api"),
                builder: parse("hub:image-api"),
            }
            .into(),
        ),
        (
            "Graph::Target",
            GraphError::Target {
                source: name_error(),
            }
            .into(),
        ),
        (
            "Graph::NoProject",
            GraphError::NoProject {
                target: "apps/nothing".to_owned(),
            }
            .into(),
        ),
        (
            "Graph::NoTask",
            GraphError::NoTask {
                task: parse("deploy"),
                target: "hub".to_owned(),
            }
            .into(),
        ),
        (
            "Graph::UnknownAddress",
            GraphError::UnknownAddress {
                address: parse("hub:nope"),
            }
            .into(),
        ),
        (
            "Graph::NoOwner",
            GraphError::NoOwner {
                folder: path("/work/scratch"),
            }
            .into(),
        ),
        (
            "Graph::OutsideWorkspace",
            GraphError::OutsideWorkspace {
                folder: path("/elsewhere"),
                workspace: path("/work"),
            }
            .into(),
        ),
        (
            "Graph::NoRelease",
            GraphError::NoRelease {
                address: parse("hub@prod"),
            }
            .into(),
        ),
        (
            "Import::NoMise",
            ImportError::NoMise {
                path: path("/w/mise.toml"),
            }
            .into(),
        ),
        (
            "Import::NotToml",
            ImportError::NotToml {
                path: path("/w/mise.toml"),
                reason: "expected `=` at line 2".to_owned(),
            }
            .into(),
        ),
        (
            "Import::Invalid",
            ImportError::Invalid {
                path: path("/w/.urepo/urepo.toml"),
                problems: problems(),
            }
            .into(),
        ),
        (
            "Import::Io",
            ImportError::Io {
                path: path("/w/.urepo/urepo.toml"),
                source: world(),
            }
            .into(),
        ),
        (
            "Init::AlreadyWorkspace",
            InitError::AlreadyWorkspace {
                folder: path("/work"),
            }
            .into(),
        ),
        (
            "Init::InsideWorkspace",
            InitError::InsideWorkspace {
                folder: path("/work/apps"),
                root: path("/work"),
            }
            .into(),
        ),
        (
            "Init::ProjectFile",
            InitError::ProjectFile {
                path: path("/work/urepo.toml"),
            }
            .into(),
        ),
        (
            "Init::Name",
            InitError::Name {
                name: "My Repo".to_owned(),
                reason: "it has capital letters and a space".to_owned(),
            }
            .into(),
        ),
        (
            "Init::Write",
            InitError::Write {
                path: path("/new/.urepo/urepo.toml"),
                source: world(),
            }
            .into(),
        ),
        (
            "Key::Pattern",
            KeyError::Pattern {
                pattern: "src/[".to_owned(),
                project: "hub".to_owned(),
                reason: "unclosed character class".to_owned(),
            }
            .into(),
        ),
        ("Key::Sys", KeyError::Sys(world()).into()),
        ("Release::NoEnvironment", ReleaseError::NoEnvironment.into()),
        (
            "Release::Setup",
            ReleaseError::Setup {
                reason: "the release needs a token".to_owned(),
            }
            .into(),
        ),
        (
            "Release::GitHub",
            ReleaseError::GitHub {
                reason: "no token: set GITHUB_TOKEN or GH_TOKEN".to_owned(),
                status: None,
            }
            .into(),
        ),
        (
            "Release::History",
            ReleaseError::History {
                reason: "no commit 10000009".to_owned(),
            }
            .into(),
        ),
        (
            "Release::Trusted",
            ReleaseError::Trusted {
                reason: "the bucket did not answer".to_owned(),
            }
            .into(),
        ),
        (
            "Release::Tasks (2)",
            ReleaseError::Tasks {
                address: parse("hub@prod"),
                source: Box::new(
                    GraphError::UnknownAddress {
                        address: parse("hub:pause"),
                    }
                    .into(),
                ),
            }
            .into(),
        ),
        (
            "Release::Tasks (4)",
            ReleaseError::Tasks {
                address: parse("hub@prod"),
                source: Box::new(world().into()),
            }
            .into(),
        ),
        (
            "Release::InstancesFile",
            ReleaseError::InstancesFile {
                address: parse("hub@prod"),
                path: path(".urepo/instances/prod/hub.toml"),
                reason: "not TOML".to_owned(),
            }
            .into(),
        ),
        (
            "Release::Rollout",
            ReleaseError::Rollout {
                project: parse("hub"),
                environment: parse("prod"),
                reason: "`north` is not an instance".to_owned(),
            }
            .into(),
        ),
        (
            "Release::NoApply",
            ReleaseError::NoApply {
                project: parse("hub"),
                environment: parse("prod"),
            }
            .into(),
        ),
        (
            "Release::UnknownExtension",
            ReleaseError::UnknownExtension {
                project: parse("hub"),
                environment: parse("prod"),
                extension: "helm".to_owned(),
            }
            .into(),
        ),
        (
            "Release::Command",
            ReleaseError::Command {
                address: parse("hub@prod"),
                key: "apply",
                reason: "exited with status 1".to_owned(),
            }
            .into(),
        ),
        (
            "Release::Override",
            ReleaseError::Override {
                reason: "a release that waives a gate gives a reason with --reason".to_owned(),
            }
            .into(),
        ),
        (
            "Release::Unwaivable",
            ReleaseError::Unwaivable {
                gate: parse("approvals"),
            }
            .into(),
        ),
        (
            "Release::NotOnBranch",
            ReleaseError::NotOnBranch {
                commit: parse("2000000a"),
                branch: "main".to_owned(),
            }
            .into(),
        ),
        (
            "Release::NoTarget",
            ReleaseError::NoTarget {
                address: parse("hub@prod"),
                reason: "staging runs nothing yet".to_owned(),
            }
            .into(),
        ),
        (
            "Release::UnknownInstance",
            ReleaseError::UnknownInstance {
                address: parse("hub@prod"),
                instance: parse("north"),
            }
            .into(),
        ),
        (
            "Stack::ComposeNotEnabled",
            StackError::ComposeNotEnabled.into(),
        ),
        (
            "Stack::NoStack",
            StackError::NoStack {
                target: "apps/web".to_owned(),
            }
            .into(),
        ),
        (
            "Stack::RequiresCycle",
            StackError::RequiresCycle {
                cycle: vec![parse("a"), parse("b"), parse("a")],
            }
            .into(),
        ),
        (
            "Stack::TooManyPorts",
            StackError::TooManyPorts {
                count: 70,
                limit: 64,
            }
            .into(),
        ),
        (
            "Stack::VariableCollision",
            StackError::VariableCollision {
                variable: "UREPO_PORT_WEB_API".to_owned(),
                first: "web-api".to_owned(),
                second: "web_api".to_owned(),
            }
            .into(),
        ),
        (
            "Stack::NoFreeBlock",
            StackError::NoFreeBlock { stale: Vec::new() }.into(),
        ),
        (
            "Stack::NoFreeBlock (stale)",
            StackError::NoFreeBlock {
                stale: vec![path("/old/worktree")],
            }
            .into(),
        ),
        (
            "Stack::PortsFile",
            StackError::PortsFile {
                path: path("/work/.urepo/local/ports.toml"),
                reason: "not TOML".to_owned(),
            }
            .into(),
        ),
        (
            "Stack::Driver (World)",
            StackError::Driver {
                project: parse("hub/db"),
                step: "start",
                source: Box::new(DriverError::World(world())),
            }
            .into(),
        ),
        (
            "Stack::Driver (Exited)",
            StackError::Driver {
                project: parse("hub/db"),
                step: "start",
                source: Box::new(DriverError::Exited {
                    command: "docker compose up".to_owned(),
                    status: Some(1),
                    output: "service db is unhealthy".to_owned(),
                }),
            }
            .into(),
        ),
        (
            "Stack::Driver (Exited, no status)",
            StackError::Driver {
                project: parse("hub/db"),
                step: "stop",
                source: Box::new(DriverError::Exited {
                    command: "docker compose down".to_owned(),
                    status: None,
                    output: String::new(),
                }),
            }
            .into(),
        ),
        (
            "Stack::Driver (Unreadable)",
            StackError::Driver {
                project: parse("hub/db"),
                step: "list its services",
                source: Box::new(DriverError::Unreadable {
                    reason: "not JSON".to_owned(),
                }),
            }
            .into(),
        ),
        ("Stack::Sys", StackError::Sys(world()).into()),
        (
            "Store::TrackedOutput",
            StoreError::TrackedOutput {
                folder: path("/work/apps/hub"),
                path: "dist/hub.txt".to_owned(),
            }
            .into(),
        ),
        (
            "Store::Pattern",
            StoreError::Pattern {
                folder: path("/work/apps/hub"),
                pattern: "dist/[".to_owned(),
                reason: "unclosed character class".to_owned(),
            }
            .into(),
        ),
        (
            "Store::MissingBlob",
            StoreError::MissingBlob {
                hash: parse(&hash("a")),
            }
            .into(),
        ),
        (
            "Store::Archive",
            StoreError::Archive {
                hash: parse(&hash("b")),
                reason: "a path leaves the project folder".to_owned(),
            }
            .into(),
        ),
        (
            "Store::Restore",
            StoreError::Restore {
                path: path("/work/apps/hub/dist/hub.txt"),
                reason: "permission denied".to_owned(),
            }
            .into(),
        ),
        (
            "Store::Git",
            StoreError::Git {
                folder: path("/work"),
                reason: "exited with status 128".to_owned(),
            }
            .into(),
        ),
        (
            "Store::NoGit",
            StoreError::NoGit {
                folder: path("/work"),
                reason: "not found".to_owned(),
            }
            .into(),
        ),
        (
            "Store::RemoteSetting",
            StoreError::RemoteSetting {
                name: "UREPO_STORE_REMOTE".to_owned(),
                value: "on".to_owned(),
                reason: "it is `off`, or unset".to_owned(),
            }
            .into(),
        ),
        (
            "Store::Event",
            StoreError::Event {
                reason: "GITHUB_EVENT_PATH is not set".to_owned(),
            }
            .into(),
        ),
        (
            "Store::Remote",
            StoreError::Remote {
                address: "s3://bucket".to_owned(),
                action: "read v1/records".to_owned(),
                reason: "no answer".to_owned(),
            }
            .into(),
        ),
        (
            "Store::RemoteRefused",
            StoreError::RemoteRefused {
                address: "s3://bucket".to_owned(),
                prefix: "trusted".to_owned(),
            }
            .into(),
        ),
        (
            "Store::NoCredentials",
            StoreError::NoCredentials {
                address: "s3://bucket".to_owned(),
                prefix: "pr/7".to_owned(),
            }
            .into(),
        ),
        ("Store::Sys", StoreError::Sys(world()).into()),
        (
            "Tool::UnknownTool",
            ToolError::UnknownTool {
                tool: parse("rubyx"),
                known: vec!["node".to_owned(), "python".to_owned()],
            }
            .into(),
        ),
        (
            "Tool::UnknownVersion",
            ToolError::UnknownVersion {
                tool: parse("node"),
                version: parse("99.0.0"),
                known: vec!["22.4.0".to_owned(), "24.18.0".to_owned()],
            }
            .into(),
        ),
        (
            "Tool::UnsupportedPlatform",
            ToolError::UnsupportedPlatform {
                tool: parse("uv"),
                version: parse("0.6.0"),
                platform: "windows-aarch64".to_owned(),
            }
            .into(),
        ),
        (
            "Tool::UnsupportedHash",
            ToolError::UnsupportedHash {
                tool: parse("python"),
                version: parse("3.13.2"),
                hash: parse(&format!("sha256:{}", "0".repeat(64))),
            }
            .into(),
        ),
        (
            "Tool::Download",
            ToolError::Download {
                tool: parse("node"),
                version: parse("24.18.0"),
                url: "https://nodejs.org/dist/v24.18.0/node.tar.gz".to_owned(),
                reason: "status 404".to_owned(),
            }
            .into(),
        ),
        (
            "Tool::HashMismatch",
            ToolError::HashMismatch {
                tool: parse("node"),
                version: parse("24.18.0"),
                expected: parse(&hash("1")),
                actual: parse(&hash("2")),
            }
            .into(),
        ),
        (
            "Tool::Unpack",
            ToolError::Unpack {
                tool: parse("node"),
                version: parse("24.18.0"),
                reason: "unexpected end of archive".to_owned(),
            }
            .into(),
        ),
        (
            "Tool::NotLocked",
            ToolError::NotLocked {
                tool: parse("node"),
                version: parse("24.18.0"),
            }
            .into(),
        ),
        (
            "Tool::NotLockedForTasks",
            ToolError::NotLockedForTasks {
                tools: vec!["node 24.18.0".to_owned()],
                tasks: vec![parse("web:bundle"), parse("web:test")],
            }
            .into(),
        ),
        (
            "Tool::NotInstalled",
            ToolError::NotInstalled {
                tool: parse("node"),
                version: parse("24.18.0"),
                folder: path("/home/user/.urepo/tools/node-24.18.0-1111"),
            }
            .into(),
        ),
        (
            "Tool::NoUrepoRelease",
            ToolError::NoUrepoRelease {
                version: parse("0.9.0"),
                url: "https://github.com/2xf-org/urepo/releases/download/v0.9.0/".to_owned(),
            }
            .into(),
        ),
        (
            "Tool::UrepoChecksums",
            ToolError::UrepoChecksums {
                version: parse("0.1.0"),
                url: "https://github.com/2xf-org/urepo/releases/download/v0.1.0/sha256sums.txt"
                    .to_owned(),
                reason: "status 500".to_owned(),
            }
            .into(),
        ),
        ("Tool::Sys", ToolError::Sys(world()).into()),
    ]
}

#[test]
fn the_text_and_exit_status_of_every_error() {
    let mut text = String::new();
    for (name, error) in every_error() {
        writeln!(
            text,
            "## {name} exit {}\n{error}\n",
            error.exit_status().code()
        )
        .expect("a string");
    }
    golden::assert_golden("errors.txt", &text);
}
