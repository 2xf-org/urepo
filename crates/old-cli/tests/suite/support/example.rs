//! A copy of one example of `examples/`, and runs of the built `urepo` in it:
//! as a person runs it, or with a clean environment for a transcript that a
//! golden freezes.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use super::binary::{self, Run};
use super::golden;
use super::normalize::Normalizer;

/// A copy of `examples/<name>` with a home folder of its own, so that the
/// store and the tools of a test never touch the machine's.
pub(crate) struct Example {
    folder: TempDir,
    home: TempDir,
}

impl Example {
    /// Copies `examples/<name>`.
    pub(crate) fn new(name: &str) -> Self {
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples")
            .join(name);
        let example = Self {
            folder: tempfile::Builder::new()
                .prefix("example-")
                .tempdir()
                .expect("a temporary folder"),
            home: tempfile::Builder::new()
                .prefix("home-")
                .tempdir()
                .expect("a temporary home"),
        };
        copy(&source, example.folder.path());
        example
    }

    pub(crate) fn path(&self, path: &str) -> PathBuf {
        self.folder.path().join(path)
    }

    pub(crate) fn read(&self, path: &str) -> String {
        fs::read_to_string(self.path(path)).expect("the file exists")
    }

    pub(crate) fn write(&self, path: &str, text: &str) {
        fs::write(self.path(path), text).expect("the file is written");
    }

    /// Appends `line` to a file.
    pub(crate) fn append(&self, path: &str, line: &str) {
        let text = self.read(path);
        self.write(path, &format!("{text}{line}\n"));
    }

    /// Runs `urepo` with `arguments` in the copy.
    pub(crate) fn urepo(&self, arguments: &[&str]) -> Run {
        self.urepo_with(arguments, &[])
    }

    /// Runs `urepo` with `arguments` in the copy and with these variables set.
    pub(crate) fn urepo_with(&self, arguments: &[&str], variables: &[(&str, &str)]) -> Run {
        let mut command = binary::command(self.folder.path(), self.home.path(), arguments);
        command.envs(variables.iter().copied());
        Run::of(command)
    }

    /// Runs a task as `urepo run <task> --json` and returns the run, which must
    /// not have failed.
    pub(crate) fn run(&self, task: &str) -> Run {
        let run = self.urepo(&["run", task, "--json"]);
        assert_eq!(run.status, 0, "{}{}", run.stdout, run.stderr);
        run
    }

    /// Runs `urepo` with `arguments` and compares its transcript with
    /// `golden/<name>.txt`.
    pub(crate) fn freeze(&self, name: &str, arguments: &[&str]) {
        let transcript = self.transcript(arguments, Stderr::AsPrinted);
        golden::assert_golden(&format!("{name}.txt"), &transcript);
    }

    /// Like [`Example::freeze`], for a run whose tasks proceed in parallel and
    /// report on standard error in the order they finish, which the
    /// transcript sorts.
    pub(crate) fn freeze_parallel(&self, name: &str, arguments: &[&str]) {
        let transcript = self.transcript(arguments, Stderr::Sorted);
        golden::assert_golden(&format!("{name}.txt"), &transcript);
    }

    /// Runs `urepo` with `arguments` and asserts that it exited 0, for a step
    /// that prepares the state a golden freezes.
    pub(crate) fn prepare(&self, arguments: &[&str]) {
        let output = self.clean_command(arguments).output().expect("urepo runs");
        assert!(
            output.status.success(),
            "urepo {arguments:?} prepares the case: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }

    /// `urepo` with `arguments` in the copy, with nothing of the machine's
    /// environment but a fixed `PATH` and the home of the copy, for a
    /// transcript. The `PATH` finds `sh` and the programs of the tasks in the
    /// same place everywhere, and without a locale variable `sort` orders
    /// bytes.
    fn clean_command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_urepo-old"));
        command
            .args(arguments)
            .current_dir(self.folder.path())
            .env_clear()
            .env("HOME", self.home.path())
            .env("USERPROFILE", self.home.path());
        #[cfg(unix)]
        command.env("PATH", "/usr/bin:/bin");
        #[cfg(windows)]
        for name in ["PATH", "SYSTEMROOT", "PATHEXT", "TEMP", "TMP"] {
            if let Some(value) = std::env::var_os(name) {
                command.env(name, value);
            }
        }
        command
    }

    fn transcript(&self, arguments: &[&str], order: Stderr) -> String {
        let output = self.clean_command(arguments).output().expect("urepo runs");
        let status = output.status.code().expect("urepo ends with a status");
        let normalizer = Normalizer::new(self.folder.path(), self.home.path());
        let stdout = normalizer.apply(&String::from_utf8(output.stdout).expect("text"));
        let mut stderr = normalizer.apply(&String::from_utf8(output.stderr).expect("text"));
        if order == Stderr::Sorted {
            let mut lines: Vec<&str> = stderr.lines().collect();
            lines.sort_unstable();
            stderr = lines.iter().map(|line| format!("{line}\n")).collect();
        }
        format!(
            "$ urepo {}\n# exit {status}\n--- stdout\n{stdout}--- stderr\n{stderr}",
            arguments.join(" ")
        )
    }
}

/// The order of the lines of standard error in a transcript.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stderr {
    AsPrinted,
    Sorted,
}

/// Copies a folder and everything in it.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("the folder is created");
    for item in fs::read_dir(from).expect("the folder can be listed") {
        let item = item.expect("a folder entry can be read");
        let target = to.join(item.file_name());
        if item.path().is_dir() {
            copy(&item.path(), &target);
        } else {
            fs::copy(item.path(), target).expect("the file is copied");
        }
    }
}
