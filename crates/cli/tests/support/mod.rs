//! What the acceptance, contract, and failure tests share: a temporary git
//! repository made from `examples/acme` or from a fixture, the stand-in
//! programs that its tasks and deploys call, the built `urepo`, the
//! simulated GitHub in [`forge`], and how a golden file is held against a
//! run.

use std::fs;
use std::io::{BufRead, BufReader, Read};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use tempfile::TempDir;

pub(crate) mod forge;

use self::forge::{GitHub, REPOSITORY};

/// The programs that the tasks, the deploys, and the services call.
const STAND_INS: [&str; 15] = [
    "uv",
    "python",
    "pytest",
    "node",
    "npm",
    "npx",
    "pnpm",
    "wrangler",
    "cargo",
    "cargo-nextest",
    "railway",
    "pulumi",
    "docker",
    "gh",
    "sh-task",
];

/// What a stand-in prints when it fails, for each command whose failure a
/// golden file shows, by its program and first word. Every other command
/// prints the failure of a test.
pub(crate) const FAILURES: [(&str, &str); 2] = [
    (
        "wrangler deploy",
        "[ERROR] A request to the Cloudflare API (/accounts/acme/workers/scripts/c) failed. Authentication error [code: 10000]",
    ),
    (
        "uv sync",
        "error: No solution found when resolving dependencies: Because there is no version of tax-rates==9.9 and d depends on tax-rates==9.9, we can conclude that d's requirements are unsatisfiable.",
    ),
];

/// The failure of a test, which every other stand-in prints.
const TEST_FAILURE: &str = "FAILED tests/test_prices.py::test_total - assert 3 == 4";

/// The shell function `fail` of the stand-in `program`: it prints what the
/// command prints when it fails, and exits with 1.
fn failure(program: &str) -> String {
    let mut cases = String::new();
    for (command, line) in FAILURES {
        if command.split(' ').next() == Some(program) {
            cases.push_str(&format!("    \"{command}\") echo \"{line}\" ;;\n"));
        }
    }
    format!(
        "fail() {{\n  case \"{program} $1\" in\n{cases}    *) echo \"{TEST_FAILURE}\" ;;\n  esac\n  exit 1\n}}"
    )
}

/// The variables of the deploy job of GitHub on `main`.
pub(crate) const DEPLOY_JOB: [(&str, &str); 4] = [
    ("GITHUB_ACTIONS", "true"),
    ("GITHUB_REF", "refs/heads/main"),
    ("GITHUB_EVENT_NAME", "repository_dispatch"),
    (
        "GITHUB_WORKFLOW_REF",
        "acme/acme/.github/workflows/deploy.yml@refs/heads/main",
    ),
];

/// The variables of a job of the check workflow on `main`.
pub(crate) const CHECK_JOB: [(&str, &str); 5] = [
    ("CI", "true"),
    ("GITHUB_ACTIONS", "true"),
    ("GITHUB_REF", "refs/heads/main"),
    ("GITHUB_EVENT_NAME", "push"),
    (
        "GITHUB_WORKFLOW_REF",
        "acme/acme/.github/workflows/check.yml@refs/heads/main",
    ),
];

/// How one run of `urepo` ended.
#[derive(Debug)]
pub(crate) struct Run {
    /// The exit status.
    pub(crate) status: i32,
    /// Standard output, with commits and times as `shown` makes them.
    pub(crate) out: String,
    /// Standard error, the same.
    pub(crate) err: String,
}

impl Run {
    /// Standard output, then standard error.
    pub(crate) fn both(&self) -> String {
        format!("{}{}", self.out, self.err)
    }
}

/// A repository with a simulated GitHub.
pub(crate) struct Repo {
    folder: TempDir,
    /// The simulated GitHub.
    pub(crate) github: GitHub,
    /// Each commit, with the name that the design gives it.
    labels: Vec<(String, String)>,
    /// The name of the repository folder.
    name: String,
}

impl Repo {
    /// `examples/acme` as one commit, named `8d2c7f0` as in the design.
    pub(crate) fn acme() -> Self {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/acme");
        Self::from_folder(&examples, "acme", /* commit */ true)
    }

    /// The fixture `name` of `tests/fixtures/<name>/tree` as one commit,
    /// named `8d2c7f0`.
    pub(crate) fn fixture(name: &str) -> Self {
        let tree = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
            .join("tree");
        Self::from_folder(&tree, name, /* commit */ true)
    }

    /// `examples/acme` with no `urepo.toml`, and nothing committed yet.
    pub(crate) fn acme_without_file() -> Self {
        let examples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/acme");
        let mut repo = Self::from_folder(&examples, "acme", /* commit */ false);
        repo.remove("urepo.toml");
        repo.commit("8d2c7f0");
        repo
    }

    /// An empty folder that is no repository.
    pub(crate) fn nowhere() -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder opens");
        fs::create_dir_all(folder.path().join("nowhere")).expect("a folder is made");
        fs::create_dir_all(folder.path().join("home")).expect("a folder is made");
        Self {
            folder,
            github: GitHub::start(),
            labels: Vec::new(),
            name: "nowhere".to_owned(),
        }
    }

    fn from_folder(from: &Path, name: &str, commit: bool) -> Self {
        let folder = tempfile::tempdir().expect("a temporary folder opens");
        copy(from, &folder.path().join(name));
        for made in ["home", "flags", "bin"] {
            fs::create_dir_all(folder.path().join(made)).expect("a folder is made");
        }
        fs::write(folder.path().join("login"), "mara").expect("a file is written");
        let mut repo = Self {
            folder,
            github: GitHub::start(),
            labels: Vec::new(),
            name: name.to_owned(),
        };
        repo.stand_ins();
        repo.git(&["init", "-q", "-b", "main"]);
        if commit {
            repo.commit("8d2c7f0");
        }
        repo
    }

    /// The root of the repository.
    pub(crate) fn root(&self) -> PathBuf {
        self.folder.path().join(&self.name)
    }

    /// The folder that holds the repository, its home, and its stand-ins.
    pub(crate) fn outside(&self) -> &Path {
        self.folder.path()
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

    /// The text of the file `path`.
    pub(crate) fn read(&self, path: &str) -> String {
        fs::read_to_string(self.root().join(path)).unwrap_or_default()
    }

    /// Replaces `old` with `new` in the file `path`, which must hold `old`.
    pub(crate) fn replace(&self, path: &str, old: &str, new: &str) {
        let text = self.read(path);
        assert!(text.contains(old), "{path} does not hold {old:?}");
        self.write(path, &text.replacen(old, new, 1));
    }

    /// Removes the file or folder `path`.
    pub(crate) fn remove(&self, path: &str) {
        let path = self.root().join(path);
        if path.is_dir() {
            fs::remove_dir_all(path).expect("a folder is removed");
        } else {
            fs::remove_file(path).expect("a file is removed");
        }
    }

    /// Sets the mode of the file `path`, such as `0o755`.
    pub(crate) fn chmod(&self, path: &str, mode: u32) {
        fs::set_permissions(self.root().join(path), fs::Permissions::from_mode(mode))
            .expect("a mode is set");
    }

    /// Makes `link` a symbolic link to `target`, which is relative to the
    /// folder of `link`.
    pub(crate) fn symlink(&self, target: &str, link: &str) {
        std::os::unix::fs::symlink(target, self.root().join(link)).expect("a link is made");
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

    /// Names the commit `sha` as the design names it, `label`.
    pub(crate) fn relabel(&mut self, sha: &str, label: &str) {
        self.labels.retain(|(known, _)| known != sha);
        self.labels.push((sha.to_owned(), label.to_owned()));
    }

    /// The words of `expected`, with each commit that the design names as
    /// its full id in this repository.
    pub(crate) fn real_words(&self, expected: &Expected) -> Vec<String> {
        expected
            .arguments
            .iter()
            .map(|word| {
                self.labels
                    .iter()
                    .find(|(_, label)| label == word)
                    .map_or_else(|| word.clone(), |(sha, _)| sha.clone())
            })
            .collect()
    }

    /// The commit of `HEAD`.
    pub(crate) fn head(&self) -> String {
        self.git(&["rev-parse", "HEAD"]).trim().to_owned()
    }

    /// Runs git with `arguments` at the root, and returns what it printed.
    pub(crate) fn git(&self, arguments: &[&str]) -> String {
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

    /// Adds a git worktree of the repository at the folder `name` beside
    /// it, on a new branch, and returns its path.
    pub(crate) fn worktree(&self, name: &str) -> PathBuf {
        let path = self.folder.path().join(name);
        let path_text = path.display().to_string();
        self.git(&["worktree", "add", "-q", "-b", name, &path_text]);
        path
    }

    /// Makes each program that runs in the folder `folder` fail.
    pub(crate) fn fail(&self, folder: &str) {
        self.flag(folder, "");
    }

    /// Makes the programs of `folder` fail one time, and pass after.
    pub(crate) fn flaky(&self, folder: &str) {
        self.flag(folder, ".flaky");
    }

    /// Makes the programs of `folder` hang, with a child that hangs too.
    pub(crate) fn hang(&self, folder: &str) {
        self.flag(folder, ".hang");
    }

    /// Makes the programs of `folder` take two seconds.
    pub(crate) fn slow(&self, folder: &str) {
        self.flag(folder, ".slow");
    }

    /// Makes the programs of `folder` pass again, and fast.
    pub(crate) fn heal(&self, folder: &str) {
        for suffix in ["", ".flaky", ".hang", ".slow"] {
            let _ = fs::remove_file(
                self.folder
                    .path()
                    .join("flags")
                    .join(format!("{folder}{suffix}")),
            );
        }
    }

    fn flag(&self, folder: &str, suffix: &str) {
        fs::write(
            self.folder
                .path()
                .join("flags")
                .join(format!("{folder}{suffix}")),
            "",
        )
        .expect("a flag is written");
    }

    /// Sets the login that the stand-in `gh` reports.
    pub(crate) fn login(&self, login: &str) {
        fs::write(self.folder.path().join("login"), login).expect("a file is written");
    }

    /// Each call of a stand-in program, as `program arguments (in folder)`,
    /// with each commit as the design names it.
    pub(crate) fn calls(&self) -> Vec<String> {
        let log = fs::read_to_string(self.folder.path().join("calls.log")).unwrap_or_default();
        self.shown(&log).lines().map(str::to_owned).collect()
    }

    /// The calls that start with `start`.
    pub(crate) fn calls_of(&self, start: &str) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|call| call.starts_with(start))
            .collect()
    }

    /// Forgets every call so far.
    pub(crate) fn forget_calls(&self) {
        let _ = fs::remove_file(self.folder.path().join("calls.log"));
    }

    /// Runs `urepo` with `arguments` at the root, on a laptop.
    pub(crate) fn urepo(&self, arguments: &[&str]) -> Run {
        self.run_in(&self.root(), arguments, &[])
    }

    /// Runs `urepo` with `arguments` at the root, with `variables` too.
    pub(crate) fn urepo_with(&self, arguments: &[&str], variables: &[(&str, &str)]) -> Run {
        self.run_in(&self.root(), arguments, variables)
    }

    /// Runs `urepo` with `arguments` in the deploy job of GitHub, on `main`.
    pub(crate) fn deploy_job(&self, arguments: &[&str]) -> Run {
        self.run_in(&self.root(), arguments, &DEPLOY_JOB)
    }

    /// Runs `urepo` with `arguments` in a job of the check workflow.
    pub(crate) fn check_job(&self, arguments: &[&str]) -> Run {
        self.run_in(&self.root(), arguments, &CHECK_JOB)
    }

    /// Runs `urepo` in `folder` with `arguments` and `variables`.
    pub(crate) fn run_in(
        &self,
        folder: &Path,
        arguments: &[&str],
        variables: &[(&str, &str)],
    ) -> Run {
        let output = self
            .command(folder, arguments, variables)
            .output()
            .expect("urepo starts");
        Run {
            status: output.status.code().unwrap_or(-1),
            out: self.shown(&String::from_utf8_lossy(&output.stdout)),
            err: self.shown(&String::from_utf8_lossy(&output.stderr)),
        }
    }

    /// Starts `urepo` in `folder`, reads `lines` lines of its output, and
    /// stops it, for a command such as `up` that follows logs.
    pub(crate) fn until_lines(&self, folder: &Path, arguments: &[&str], lines: usize) -> String {
        self.shown(&self.until_lines_raw(folder, arguments, lines))
    }

    /// The same, as printed, with no commit, time, or port hidden.
    pub(crate) fn until_lines_raw(
        &self,
        folder: &Path,
        arguments: &[&str],
        lines: usize,
    ) -> String {
        let mut child = self
            .command(folder, arguments, &[])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("urepo starts");
        let mut read = String::new();
        if let Some(stdout) = child.stdout.take() {
            for line in BufReader::new(stdout).lines().take(lines) {
                let Ok(line) = line else { break };
                read.push_str(&line);
                read.push('\n');
            }
        }
        let _ = child.kill();
        let mut err = String::new();
        if let Some(mut stderr) = child.stderr.take() {
            let _ = stderr.read_to_string(&mut err);
        }
        let _ = child.wait();
        format!("{read}{err}")
    }

    /// The command that starts `urepo`, with an empty environment but for
    /// the stand-ins, the home, and the simulated GitHub.
    pub(crate) fn command(
        &self,
        folder: &Path,
        arguments: &[&str],
        variables: &[(&str, &str)],
    ) -> Command {
        let path = format!(
            "{}:{}",
            self.folder.path().join("bin").display(),
            std::env::var("PATH").unwrap_or_default()
        );
        let mut command = Command::new(env!("CARGO_BIN_EXE_urepo"));
        command
            .args(arguments)
            .current_dir(folder)
            .env_clear()
            .env("PATH", path)
            .env("HOME", self.folder.path().join("home"))
            .env("GITHUB_API_URL", self.github.address())
            .env("GITHUB_TOKEN", "acme-token")
            .env("GITHUB_REPOSITORY", REPOSITORY)
            .envs(variables.iter().copied());
        command
    }

    /// `text` with each commit as the design names it, each time as `#s`,
    /// each local port as `#`, and the version of urepo as `<version>`.
    pub(crate) fn shown(&self, text: &str) -> String {
        let mut shown = text.replace(env!("CARGO_PKG_VERSION"), "<version>");
        for (sha, label) in &self.labels {
            shown = shown.replace(&sha[..7], label);
        }
        without_ports(&without_times(&shown))
    }

    /// Writes the stand-in programs. Each one adds a line to `calls.log`
    /// when it starts, and a line that starts with `done` when it ends.
    /// `wrangler deploy` also logs the last line of the `index.html` that it
    /// sends. `npm run build` and `pnpm run build` copy `index.html` to
    /// `dist`. `gh api user` prints the login of the file `login`.
    ///
    /// A program fails in a folder that has a flag, fails one time in a
    /// folder with a `.flaky` flag, takes two seconds in a folder with a
    /// `.slow` flag, and hangs with a child in a folder with a `.hang` flag.
    /// A program that fails prints what the real one prints: [`FAILURES`]
    /// holds the line of each.
    fn stand_ins(&self) {
        let bin = self.folder.path().join("bin");
        let log = self.folder.path().join("calls.log");
        let flags = self.folder.path().join("flags");
        let login = self.folder.path().join("login");
        for program in STAND_INS {
            let script = format!(
                r#"#!/bin/sh
{failure}
echo "{program} $* (in $(basename "$PWD"))" >> '{log}'
here="$(basename "$PWD")"
if [ -e '{flags}'/"$here".hang ]; then
  sleep 600 &
  echo $! > '{flags}'/"$here".child
  wait
fi
if [ -e '{flags}'/"$here".slow ]; then
  sleep 2
fi
if [ -e '{flags}'/"$here".flaky ]; then
  rm '{flags}'/"$here".flaky
  fail "$@"
fi
if [ -e '{flags}'/"$here" ]; then
  fail "$@"
fi
if [ "{program} $1 $2" = "npm run build" ] || [ "{program} $1 $2" = "pnpm run build" ]; then
  mkdir -p dist && cp index.html dist/ 2>/dev/null || touch dist/index.html
fi
if [ "{program} $1" = "wrangler deploy" ]; then
  assets=""
  previous=""
  for word in "$@"; do
    [ "$previous" = "--assets" ] && assets="$word"
    previous="$word"
  done
  echo "wrangler sends $(tail -n 1 "$assets/index.html" 2>/dev/null) (in $here)" >> '{log}'
fi
if [ "{program} $1 $2" = "gh api user" ]; then
  printf '{{"login": "%s"}}\n' "$(cat '{login}')"
fi
if [ "{program} $1 $2" = "gh auth token" ]; then
  echo acme-token
fi
echo "done {program} $* (in $here)" >> '{log}'
"#,
                log = log.display(),
                flags = flags.display(),
                login = login.display(),
                failure = failure(program),
            );
            let path = bin.join(program);
            fs::write(&path, script).expect("a stand-in is written");
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755))
                .expect("a stand-in can run");
        }
    }

    /// Whether a child of a hanging stand-in in `folder` still runs.
    pub(crate) fn child_runs(&self, folder: &str) -> bool {
        let pid = fs::read_to_string(
            self.folder
                .path()
                .join("flags")
                .join(format!("{folder}.child")),
        )
        .unwrap_or_default();
        let pid = pid.trim();
        !pid.is_empty()
            && Command::new("kill")
                .args(["-0", pid])
                .status()
                .is_ok_and(|status| status.success())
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

/// `text` with the digits after each `localhost:` as `#`, padded to keep
/// the columns.
fn without_ports(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find("localhost:") {
        let (before, after) = rest.split_at(at + "localhost:".len());
        shown.push_str(before);
        let digits = after.chars().take_while(char::is_ascii_digit).count();
        if digits > 0 {
            shown.push_str(&"#".repeat(digits));
        }
        rest = &after[digits..];
    }
    shown.push_str(rest);
    shown
}

/// The ports after each `localhost:` in `text`, before `shown` hides them.
pub(crate) fn ports(text: &str) -> Vec<String> {
    text.split("localhost:")
        .skip(1)
        .map(|after| after.chars().take_while(char::is_ascii_digit).collect())
        .collect()
}

/// One command of a golden file, and what it prints.
pub(crate) struct Expected {
    /// The program, `urepo` or a program of a pinned tool.
    pub(crate) program: String,
    /// The words after the program.
    pub(crate) arguments: Vec<String>,
    /// What it prints, standard output and then standard error.
    pub(crate) output: String,
}

impl Expected {
    /// The arguments as `&str`.
    pub(crate) fn words(&self) -> Vec<&str> {
        self.arguments.iter().map(String::as_str).collect()
    }
}

/// The commands of the golden file `name` of `folder`, relative to the
/// package. Each starts with `$ `, and a blank line comes before each
/// command after the first.
pub(crate) fn read_golden(folder: &str, name: &str) -> Vec<Expected> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(folder)
        .join(name);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("the golden file {} is there: {error}", path.display()));
    let mut commands: Vec<Expected> = Vec::new();
    for line in text.lines() {
        if let Some(command) = line.strip_prefix("$ ") {
            if let Some(last) = commands.last_mut()
                && last.output.ends_with("\n\n")
            {
                last.output.pop();
            }
            let mut arguments = words(command);
            let program = arguments.remove(0);
            commands.push(Expected {
                program,
                arguments,
                output: String::new(),
            });
        } else if let Some(last) = commands.last_mut() {
            last.output.push_str(line);
            last.output.push('\n');
        }
    }
    commands
}

/// The words of a command line, with `"..."` as one word.
fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut started = false;
    for character in line.chars() {
        match character {
            '"' => {
                quoted = !quoted;
                started = true;
            }
            ' ' if !quoted => {
                if started {
                    words.push(std::mem::take(&mut word));
                    started = false;
                }
            }
            character => {
                word.push(character);
                started = true;
            }
        }
    }
    if started {
        words.push(word);
    }
    words
}
