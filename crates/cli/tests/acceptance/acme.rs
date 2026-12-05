//! A temporary git repository made from `examples/acme`, the stand-in
//! programs that its tasks and deploys call, and the built `urepo`.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

use tempfile::TempDir;

use crate::github::{GitHub, REPOSITORY};

/// The programs that the tasks and the deploys of `acme` call.
const STAND_INS: [&str; 6] = ["uv", "python", "pytest", "node", "npm", "wrangler"];

/// The variables of the deploy job of GitHub on `main`.
const DEPLOY_JOB: [(&str, &str); 4] = [
    ("GITHUB_ACTIONS", "true"),
    ("GITHUB_REF", "refs/heads/main"),
    ("GITHUB_EVENT_NAME", "repository_dispatch"),
    (
        "GITHUB_WORKFLOW_REF",
        "acme/acme/.github/workflows/deploy.yml@refs/heads/main",
    ),
];

/// How one run of `urepo` ended.
#[derive(Debug)]
pub(crate) struct Run {
    /// The exit status.
    pub(crate) status: i32,
    /// Standard output.
    pub(crate) out: String,
    /// Standard error.
    pub(crate) err: String,
}

/// The repository `acme`, with a simulated GitHub.
pub(crate) struct Acme {
    folder: TempDir,
    /// The simulated GitHub.
    pub(crate) github: GitHub,
    /// Each commit, with the name that the design gives it.
    labels: Vec<(String, String)>,
}

impl Acme {
    /// `examples/acme` as one commit, named `8d2c7f0` as in the design.
    pub(crate) fn new() -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder opens");
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/acme");
        copy(&examples, &folder.path().join("acme"));
        fs::create_dir_all(folder.path().join("home")).expect("a folder is made");
        fs::create_dir_all(folder.path().join("flags")).expect("a folder is made");
        let mut acme = Self {
            folder,
            github: GitHub::start(),
            labels: Vec::new(),
        };
        acme.stand_ins();
        acme.git(&["init", "-q", "-b", "main"]);
        acme.commit("8d2c7f0");
        acme
    }

    /// The root of the repository.
    pub(crate) fn root(&self) -> PathBuf {
        self.folder.path().join("acme")
    }

    /// Adds `text` at the end of the file `path`.
    pub(crate) fn append(&self, path: &str, text: &str) {
        let mut old = fs::read_to_string(self.root().join(path)).unwrap_or_default();
        old.push_str(text);
        self.write(path, &old);
    }

    /// Writes the file `path`.
    pub(crate) fn write(&self, path: &str, text: &str) {
        let path = self.root().join(path);
        fs::create_dir_all(path.parent().expect("a file is in a folder"))
            .expect("a folder is made");
        fs::write(path, text).expect("a file is written");
    }

    /// Commits every change as the commit that the design names `label`,
    /// and returns its id.
    pub(crate) fn commit(&mut self, label: &str) -> String {
        self.git(&["add", "-A"]);
        self.git(&[
            "-c",
            "user.name=acme",
            "-c",
            "user.email=acme@example.com",
            "commit",
            "-q",
            "--allow-empty",
            "-m",
            label,
        ]);
        let sha = self.git(&["rev-parse", "HEAD"]).trim().to_owned();
        self.labels.push((sha.clone(), label.to_owned()));
        sha
    }

    /// Makes each program that runs in the folder of `project` fail.
    pub(crate) fn fail(&self, project: &str) {
        fs::write(self.folder.path().join("flags").join(project), "").expect("a flag is written");
    }

    /// Makes the programs of `project` pass again.
    pub(crate) fn heal(&self, project: &str) {
        fs::remove_file(self.folder.path().join("flags").join(project)).expect("the flag is there");
    }

    /// Each call of a stand-in program, as `program arguments (in folder)`,
    /// with each commit as the design names it.
    pub(crate) fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.folder.path().join("calls.log")).unwrap_or_default();
        self.shown(&log).lines().map(str::to_owned).collect()
    }

    /// Runs `urepo` with `arguments` on a laptop.
    pub(crate) fn urepo(&self, arguments: &[&str]) -> Run {
        self.run(arguments, &[])
    }

    /// Runs `urepo` with `arguments` in the deploy job of GitHub, on `main`.
    pub(crate) fn deploy_job(&self, arguments: &[&str]) -> Run {
        self.run(arguments, &DEPLOY_JOB)
    }

    fn run(&self, arguments: &[&str], variables: &[(&str, &str)]) -> Run {
        let path = format!(
            "{}:{}",
            self.folder.path().join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let output = Command::new(env!("CARGO_BIN_EXE_urepo"))
            .args(arguments)
            .current_dir(self.root())
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.folder.path().join("home"))
            .env("GITHUB_API_URL", self.github.address())
            .env("GITHUB_TOKEN", "acme-token")
            .env("GITHUB_REPOSITORY", REPOSITORY)
            .envs(variables.iter().copied())
            .output()
            .expect("urepo starts");
        Run {
            status: output.status.code().unwrap_or(-1),
            out: self.shown(&String::from_utf8_lossy(&output.stdout)),
            err: self.shown(&String::from_utf8_lossy(&output.stderr)),
        }
    }

    /// `text` with each commit as the design names it, and each time as
    /// `#s`.
    pub(crate) fn shown(&self, text: &str) -> String {
        let mut shown = text.to_owned();
        for (sha, label) in &self.labels {
            shown = shown.replace(&sha[..7], label);
        }
        without_times(&shown)
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = Command::new("git")
            .args(arguments)
            .current_dir(self.root())
            .env("HOME", self.folder.path().join("home"))
            .output()
            .expect("git starts");
        assert!(
            output.status.success(),
            "git {arguments:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8_lossy(&output.stdout).into_owned()
    }

    /// Writes the stand-in programs. Each one adds a line to `calls.log`.
    /// `npm run build` copies `index.html` to `dist`. A program fails in the
    /// folder of a project that has a flag.
    fn stand_ins(&self) {
        let bin = self.folder.path().join("bin");
        fs::create_dir_all(&bin).expect("a folder is made");
        let log = self.folder.path().join("calls.log");
        let flags = self.folder.path().join("flags");
        for program in STAND_INS {
            let script = format!(
                r#"#!/bin/sh
echo "{program} $* (in $(basename "$PWD"))" >> '{log}'
if [ -e '{flags}'/"$(basename "$PWD")" ]; then
  echo "FAILED tests/test_prices.py::test_total - assert 3 == 4"
  exit 1
fi
if [ "{program} $1 $2" = "npm run build" ]; then
  mkdir -p dist && cp index.html dist/
fi
"#,
                log = log.display(),
                flags = flags.display(),
            );
            let path = bin.join(program);
            fs::write(&path, script).expect("a stand-in is written");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .expect("a stand-in can run");
        }
    }
}

/// Copies the folder `from` to `to`.
fn copy(from: &Path, to: &Path) {
    fs::create_dir_all(to).expect("a folder is made");
    for entry in fs::read_dir(from).expect("the example is there") {
        let entry = entry.expect("an entry reads");
        let target = to.join(entry.file_name());
        if entry.file_type().expect("an entry has a type").is_dir() {
            copy(&entry.path(), &target);
        } else {
            fs::copy(entry.path(), target).expect("a file copies");
        }
    }
}

/// `text` with each word that is a time, such as `3s` or `1m4s`, as `#s`.
fn without_times(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut word = String::new();
    for character in text.chars().chain(std::iter::once('\n')) {
        if character == ' ' || character == '\n' {
            let is_time = word.ends_with('s')
                && word.len() > 1
                && word[..word.len() - 1]
                    .chars()
                    .all(|character| character.is_ascii_digit() || character == 'm')
                && word.starts_with(|character: char| character.is_ascii_digit());
            shown.push_str(if is_time { "#s" } else { &word });
            word.clear();
            shown.push(character);
        } else {
            word.push(character);
        }
    }
    shown.pop();
    shown
}
