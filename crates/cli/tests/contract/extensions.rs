//! A language from the file and a language from a program, in `urepo list`
//! and `urepo run`. They belong to track X.

use super::*;
use crate::support::stand_ins::tools::serve;

/// `acme` with the Go project `e`, from `[lang.go]`, and the Zig project
/// `f`, from the pinned program `urepo-lang-zig`, a made-up tool with a
/// local address.
fn with_extensions() -> Repo {
    let mut repo = Repo::acme();
    repo.replace(
        "urepo.toml",
        "[tools]\n",
        "[tools]\nurepo-lang-zig = \"1.0.0\"\n",
    );
    repo.append(
        "urepo.toml",
        &serve(&repo, "urepo-lang-zig", &["urepo-lang-zig"]),
    );
    repo.append(
        "urepo.toml",
        "\n[lang.go]\ndetect = \"go.mod\"\n\n[lang.go.task]\ntest = \"sh-task go-test\"\n",
    );
    repo.write("e/go.mod", "module e\n");
    repo.write("f/build.zig", "pub fn build() void {}\n");
    repo.commit("5d0e3a1");
    repo
}

/// The row of `project` in what `urepo list` prints, with its words.
fn row(out: &str, project: &str) -> Vec<String> {
    out.lines()
        .map(|line| {
            line.split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>()
        })
        .find(|words| words.first().map(String::as_str) == Some(project))
        .unwrap_or_else(|| panic!("urepo list shows no row {project}:\n{out}"))
}

#[test]
fn list_shows_the_projects_of_the_file_and_of_a_program() {
    let repo = with_extensions();
    let run = repo.urepo(&["list"]);
    assert_eq!(run.status, 0, "{}", run.both());
    assert_eq!(row(&run.out, "e"), ["e", "go", "test"]);
    assert_eq!(row(&run.out, "f"), ["f", "zig", "test"]);
    assert_eq!(row(&run.out, "a")[1], "python");
    let run = repo.urepo(&["list", "f"]);
    assert_eq!(run.status, 0, "{}", run.both());
    assert!(
        run.out.contains("sh-task zig-test") && run.out.contains("zig"),
        "{}",
        run.out
    );
}

/// The program of an extension is a pinned tool: the lock holds its
/// archive, and urepo installs it in the tools of the home.
#[test]
fn an_extension_program_installs_as_a_pinned_tool() {
    let repo = with_extensions();
    let run = repo.urepo(&["list"]);
    assert_eq!(run.status, 0, "{}", run.both());
    assert!(
        repo.read("urepo.lock").contains("urepo-lang-zig"),
        "{}",
        repo.read("urepo.lock")
    );
    let tools = repo.outside().join("home/.urepo/tools");
    let installed = std::fs::read_dir(&tools)
        .expect("the tools are installed")
        .any(|entry| {
            entry
                .expect("an entry")
                .file_name()
                .to_string_lossy()
                .starts_with("urepo-lang-zig-1.0.0-")
        });
    assert!(installed, "urepo-lang-zig is installed from its archive");
}

#[test]
fn run_runs_the_tasks_of_the_file_and_of_a_program() {
    let repo = with_extensions();
    let run = repo.urepo(&["run", "e:test", "f:test"]);
    assert_eq!(run.status, 0, "{}", run.both());
    let calls = repo.calls_of("sh-task");
    assert!(
        calls.contains(&"sh-task go-test (in e)".to_owned()),
        "{calls:?}"
    );
    assert!(
        calls.contains(&"sh-task zig-test (in f)".to_owned()),
        "{calls:?}"
    );
}

#[test]
fn a_program_is_asked_again_only_when_a_file_that_it_read_changes() {
    let repo = with_extensions();
    let asked = || repo.calls_of("urepo-lang-zig").len();
    assert_eq!(repo.urepo(&["list"]).status, 0);
    assert_eq!(asked(), 2, "find for the repository, and tasks for f");
    assert_eq!(repo.urepo(&["list"]).status, 0);
    assert_eq!(asked(), 2, "the answers are kept");
    repo.append("a/app.py", "\n# more\n");
    assert_eq!(repo.urepo(&["list"]).status, 0);
    assert_eq!(asked(), 2, "a file that the program did not read");
    repo.append("f/build.zig", "// more\n");
    assert_eq!(repo.urepo(&["list"]).status, 0);
    assert_eq!(asked(), 4, "a file that the program read");
}

#[test]
fn a_program_that_fails_fails_the_command_with_its_fix() {
    let repo = with_extensions();
    repo.fail("acme");
    let run = repo.urepo(&["list"]);
    assert_ne!(run.status, 0);
    assert!(
        run.err
            .contains("urepo-lang-zig cannot answer find: it exited with status 1")
            && run
                .err
                .contains("fix: correct urepo-lang-zig, or pin a version of it that answers"),
        "{}",
        run.err
    );
}
