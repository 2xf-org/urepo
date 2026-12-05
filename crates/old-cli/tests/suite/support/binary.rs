//! A run of the built `urepo`: the command, started so that it never reaches
//! GitHub, a bucket or the machine's home folder, and how it ended.

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::LazyLock;

use serde_json::Value;

/// The real `rustup` and `cargo` folders, which the `HOME` of a test hides.
static RUSTUP_HOME: LazyLock<PathBuf> = LazyLock::new(|| real_home(".rustup", "RUSTUP_HOME"));
static CARGO_HOME: LazyLock<PathBuf> = LazyLock::new(|| real_home(".cargo", "CARGO_HOME"));

/// The folder `variable` names, or `default` in the home folder.
fn real_home(default: &str, variable: &str) -> PathBuf {
    env::var_os(variable).map_or_else(
        || {
            let home = env::var_os("HOME")
                .or_else(|| env::var_os("USERPROFILE"))
                .expect("a home folder");
            PathBuf::from(home).join(default)
        },
        PathBuf::from,
    )
}

/// The variables that would make `urepo` call GitHub or a bucket, or read a
/// workflow run that is not the test's, such as the run CI tests in.
const OUTSIDE_VARIABLES: [&str; 14] = [
    "GITHUB_TOKEN",
    "GH_TOKEN",
    "GITHUB_ACTIONS",
    "GITHUB_ACTOR",
    "GITHUB_EVENT_NAME",
    "GITHUB_EVENT_PATH",
    "GITHUB_OUTPUT",
    "GITHUB_REF",
    "GITHUB_REPOSITORY",
    "GITHUB_RUN_ATTEMPT",
    "GITHUB_RUN_ID",
    "GITHUB_STEP_SUMMARY",
    "AWS_ACCESS_KEY_ID",
    "AWS_SECRET_ACCESS_KEY",
];

/// `urepo` ready to start with `arguments` in `folder`, with `home` as its
/// `HOME` and `USERPROFILE` and none of the outside variables, whatever the
/// machine holds.
pub(crate) fn command(folder: &Path, home: &Path, arguments: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_urepo-old"));
    for name in OUTSIDE_VARIABLES {
        command.env_remove(name);
    }
    command
        .args(arguments)
        .current_dir(folder)
        .env("HOME", home)
        .env("USERPROFILE", home)
        .env("RUSTUP_HOME", &*RUSTUP_HOME)
        .env("CARGO_HOME", &*CARGO_HOME);
    command
}

/// How one run of `urepo` ended.
#[derive(Debug)]
pub(crate) struct Run {
    /// The exit status.
    pub(crate) status: i32,
    /// What it printed on standard output.
    pub(crate) stdout: String,
    /// What it printed on standard error.
    pub(crate) stderr: String,
}

impl Run {
    /// Runs `command` to the end.
    pub(crate) fn of(mut command: Command) -> Self {
        let output: Output = command.output().expect("urepo runs");
        Self {
            status: output.status.code().expect("urepo ends with a status"),
            stdout: String::from_utf8(output.stdout).expect("text on standard output"),
            stderr: String::from_utf8(output.stderr).expect("text on standard error"),
        }
    }

    /// The standard output as one JSON document.
    pub(crate) fn document(&self) -> Value {
        serde_json::from_str(&self.stdout)
            .unwrap_or_else(|error| panic!("{error}: {}{}", self.stdout, self.stderr))
    }

    /// The state of each task of a run, in the order the document lists
    /// them, as `task state`.
    pub(crate) fn states(&self) -> Vec<String> {
        self.document()["tasks"]
            .as_array()
            .expect("a list of tasks")
            .iter()
            .map(|task| {
                format!(
                    "{} {}",
                    task["task"].as_str().expect("an address"),
                    task["state"].as_str().expect("a state")
                )
            })
            .collect()
    }
}
