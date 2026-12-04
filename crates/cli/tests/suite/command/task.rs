//! `urepo task run`, `urepo task why` and `urepo task list`, and the
//! shortcut `urepo run`.

use std::collections::BTreeMap;
use std::path::Path;

use crate::support::binary::Run;
use crate::support::workspace::{
    Workspace, cargo_workspace, explicit_workspace, running_workspace,
};

/// The explicit workspace without tools, so that `task list` can compute
/// every key.
fn untooled_workspace() -> Workspace {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "packages/core/urepo.toml",
        "[project]\nname = \"core\"\n\n[task.build]\nrun = \"echo core\"\ndescription = \"Build the core\"\n",
    );
    workspace.write(
        "packages/docs/urepo.toml",
        "[project]\nname = \"docs\"\n\n[task.build]\nrun = \"echo docs\"\n",
    );
    workspace.write(
        "apps/web/urepo.toml",
        "[project]\nname = \"web\"\ndepends = [\"core\", \"docs\"]\n\n[task.build]\nrun = \"echo web\"\nafter = [\"^build\"]\ndescription = \"Build the site\"\n\n[task.test]\nrun = \"echo test\"\nafter = [\"build\"]\n",
    );
    workspace
}

#[test]
fn task_list_shows_every_task_with_its_description() {
    let workspace = untooled_workspace();
    let run = workspace.urepo(&["task", "list"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("web:build"), "{}", run.stdout);
    assert!(run.stdout.contains("Build the core"), "{}", run.stdout);
    assert!(run.stdout.contains("explicit"), "{}", run.stdout);
}

#[test]
fn task_list_of_a_target_shows_only_that_project() {
    let workspace = untooled_workspace();
    let run = workspace.urepo(&["task", "list", "web", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let tasks: Vec<&str> = document["tasks"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|entry| entry["task"].as_str().expect("an address"))
        .collect();
    assert_eq!(tasks, ["web:build", "web:test"]);
}

#[test]
fn task_list_without_a_target_covers_the_current_folder() {
    let workspace = untooled_workspace();
    let run = workspace.urepo_in(Path::new("packages/core"), &["task", "list"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("core:build"), "{}", run.stdout);
    assert!(!run.stdout.contains("web:build"), "{}", run.stdout);
}

#[test]
fn task_list_of_an_unknown_target_exits_2() {
    let workspace = explicit_workspace();
    assert_eq!(workspace.urepo(&["task", "list", "missing"]).status, 2);
}

#[test]
fn task_list_names_what_each_task_waits_for() {
    let workspace = explicit_workspace();
    let run = workspace.urepo(&["task", "list", "web", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let build = document["tasks"]
        .as_array()
        .expect("a list")
        .iter()
        .find(|task| task["task"] == "web:build")
        .expect("web:build");
    assert_eq!(
        build["after"],
        serde_json::json!(["core:build", "docs:build"])
    );
    let text = workspace.urepo(&["task", "list", "web"]);
    let line = text
        .stdout
        .lines()
        .find(|line| line.starts_with("web:build"))
        .expect("the row of web:build");
    assert!(line.contains("core:build, docs:build"), "{line}");
}

/// The Cargo workspace's root project holds the tasks, which run Cargo once
/// over every crate; its members have none.
#[test]
fn the_cargo_extension_supplies_the_tasks_of_the_cargo_workspace() {
    let Some(workspace) = cargo_workspace() else {
        return;
    };
    workspace.urepo(&["config", "init"]);
    let list = workspace.urepo(&["task", "list", "--json"]);
    assert_eq!(list.status, 0, "{}{}", list.stdout, list.stderr);
    let document: serde_json::Value = serde_json::from_str(&list.stdout).expect("one document");
    let cargo: Vec<&str> = document["tasks"]
        .as_array()
        .expect("a list")
        .iter()
        .filter(|task| task["supplier"]["id"] == "cargo")
        .map(|task| task["task"].as_str().expect("an address"))
        .collect();
    assert_eq!(cargo.len(), 4, "{cargo:?}");
    assert!(
        cargo.iter().all(|task| !task.starts_with("crates/")),
        "{cargo:?}"
    );
}

/// The state each task of a `--json` run ended in, by address.
fn states(run: &Run) -> BTreeMap<String, String> {
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    document["tasks"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|task| {
            (
                task["task"].as_str().expect("an address").to_owned(),
                task["state"].as_str().expect("a state").to_owned(),
            )
        })
        .collect()
}

#[test]
fn the_first_run_runs_every_task_and_the_second_finds_them_current() {
    let workspace = running_workspace();
    let first = workspace.urepo(&["task", "run", "build", "--json"]);
    assert_eq!(first.status, 0, "{}", first.stderr);
    assert!(states(&first).values().all(|state| state == "ran"));
    assert_eq!(workspace.ran().len(), 3);
    let second = workspace.urepo(&["task", "run", "build", "--json"]);
    assert_eq!(second.status, 0, "{}", second.stderr);
    assert!(states(&second).values().all(|state| state == "current"));
    assert_eq!(workspace.ran().len(), 3, "nothing ran again");
}

#[test]
fn a_task_shows_its_output_on_standard_error_after_its_address() {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.hi]\nrun = \"echo hello\"\n",
    );
    let run = workspace.urepo(&["task", "run", "hi"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stderr.contains("a:hi | hello"), "{}", run.stderr);
    assert!(run.stderr.contains("a:hi  ran"), "{}", run.stderr);
    assert!(run.stdout.contains("a:hi"), "{}", run.stdout);
    assert!(!run.stdout.contains("hello"), "{}", run.stdout);
}

#[test]
fn a_failing_task_exits_1_and_shows_its_output_under_the_table() {
    let workspace = failing_workspace();
    let run = workspace.urepo(&["task", "run", "bad"]);
    assert_eq!(run.status, 1, "{}", run.stderr);
    assert!(run.stdout.contains("a:bad failed:"), "{}", run.stdout);
    assert!(run.stdout.contains("  oops"), "{}", run.stdout);
    assert!(
        run.stdout.contains("exited with status 3"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_dry_run_runs_nothing_and_says_what_would_run() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["task", "run", "build", "--dry-run", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(workspace.ran().is_empty());
    let states = states(&run);
    assert_eq!(states["lib:build"], "stale");
    assert_eq!(states["app:build"], "waiting");
    let text = workspace.urepo(&["task", "run", "build", "--dry-run"]);
    assert!(text.stdout.starts_with("dry run:"), "{}", text.stdout);
}

#[test]
fn all_runs_current_tasks_again() {
    let workspace = running_workspace();
    workspace.urepo(&["task", "run", "build"]);
    let run = workspace.urepo(&["task", "run", "build", "--all", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(states(&run).values().all(|state| state == "ran"));
    assert_eq!(workspace.ran().len(), 6);
}

#[test]
fn fail_fast_blocks_the_tasks_that_had_not_finished() {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "bad/urepo.toml",
        "[project]\nname = \"bad\"\n\n[task.check]\nrun = \"exit 1\"\n",
    );
    workspace.write(
        "slow/urepo.toml",
        "[project]\nname = \"slow\"\n\n[task.check]\nrun = \"sleep 3; echo done\"\n",
    );
    let run = workspace.urepo(&["task", "run", "check", "--fail-fast", "--json"]);
    assert_eq!(run.status, 1, "{}", run.stderr);
    let states = states(&run);
    assert_eq!(states["bad:check"], "failed");
    assert_eq!(states["slow:check"], "blocked");
}

#[test]
fn arguments_after_two_dashes_reach_the_command_and_make_the_run_partial() {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.say]\nrun = \"echo said\"\n",
    );
    let run = workspace.urepo(&["task", "run", "say", "a", "--", "hello", "world"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(
        run.stderr.contains("a:say | said hello world"),
        "{}",
        run.stderr
    );
    assert!(run.stdout.contains("partial"), "{}", run.stdout);
}

#[test]
fn json_prints_one_document_on_standard_output_and_the_output_on_standard_error() {
    let workspace = failing_workspace();
    let run = workspace.urepo(&["task", "run", "bad", "--json"]);
    assert_eq!(run.status, 1);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["v"], 1);
    assert_eq!(document["outcome"], "failed");
    assert!(run.stderr.contains("a:bad | oops"), "{}", run.stderr);
}

#[test]
fn urepo_run_is_urepo_task_run() {
    let workspace = running_workspace();
    let shortcut = workspace.urepo(&["run", "build", "--dry-run", "--json"]);
    let full = workspace.urepo(&["task", "run", "build", "--dry-run", "--json"]);
    assert_eq!(shortcut.status, 0, "{}", shortcut.stderr);
    assert_eq!(shortcut.stdout, full.stdout);
    assert_eq!(workspace.urepo(&["run", "build"]).status, 0);
    assert_eq!(workspace.ran().len(), 3);
}

#[test]
fn running_a_task_that_no_project_has_exits_2() {
    let workspace = running_workspace();
    assert_eq!(workspace.urepo(&["task", "run", "missing"]).status, 2);
}

#[test]
fn why_after_an_edit_names_the_changed_file() {
    let workspace = running_workspace();
    workspace.urepo(&["task", "run", "build"]);
    workspace.write("lib/in.txt", "two\n");
    let run = workspace.urepo(&["task", "why", "lib:build"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("stale"), "{}", run.stdout);
    assert!(run.stdout.contains("lib/in.txt"), "{}", run.stdout);
    assert!(run.stdout.contains("modified"), "{}", run.stdout);
}

#[test]
fn why_a_task_is_current_names_the_record() {
    let workspace = running_workspace();
    workspace.urepo(&["task", "run", "build"]);
    let run = workspace.urepo(&["task", "why", "lib:build", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["state"], "current");
    assert!(document["record"].is_object(), "{document}");
}

#[test]
fn list_says_which_tasks_are_current_and_which_are_stale() {
    let workspace = running_workspace();
    workspace.urepo(&["task", "run", "build", "lib"]);
    let run = workspace.urepo(&["task", "list"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let state_of = |task: &str| {
        run.stdout
            .lines()
            .find(|line| line.starts_with(task))
            .and_then(|line| line.split_whitespace().nth(1))
            .unwrap_or_else(|| panic!("{task} in {}", run.stdout))
    };
    assert_eq!(state_of("lib:build"), "current");
    assert_eq!(state_of("docs:build"), "stale");
}

/// A root file with no extension and no tool.
const EMPTY_ROOT: &str = "[workspace]\nname = \"site\"\nurepo = \"0.1.0\"\n";

/// A project `a` with a task that fails with status 3 after printing, and one
/// that succeeds.
fn failing_workspace() -> Workspace {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.bad]\nrun = \"echo oops; exit 3\"\n\n[task.good]\nrun = \"echo fine\"\n",
    );
    workspace
}

/// Project `a` needs `node`, which no lock file pins, and project `b` needs
/// no tool.
fn unlocked_workspace() -> Workspace {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[tools]\nnode = \"24.18.0\"\n\n[task.build]\nrun = \"echo a\"\n",
    );
    workspace.write(
        "b/urepo.toml",
        "[project]\nname = \"b\"\n\n[task.build]\nrun = \"echo b\"\n",
    );
    workspace
}

#[test]
fn list_shows_a_task_whose_tool_is_not_locked_with_its_key_unknown() {
    let workspace = unlocked_workspace();
    let run = workspace.urepo(&["task", "list", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let tasks = document["tasks"].as_array().expect("a list of tasks");
    let a = tasks
        .iter()
        .find(|task| task["task"] == "a:build")
        .expect("a:build is listed");
    assert_eq!(a["state"], "key_unknown");
    assert_eq!(a["reason"]["why"], "tool_not_locked");
    let text = workspace.urepo(&["task", "list"]);
    assert!(
        text.stdout
            .contains("a:build node 24.18.0 is not in .urepo/urepo.lock"),
        "{}",
        text.stdout
    );
}

#[test]
fn why_says_which_tool_leaves_the_key_unknown_and_what_to_run() {
    let workspace = unlocked_workspace();
    let run = workspace.urepo(&["task", "why", "a:build"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(run.stdout.contains("key unknown"), "{}", run.stdout);
    assert!(
        run.stdout.contains("run `urepo tool lock`"),
        "{}",
        run.stdout
    );
}

#[test]
fn a_run_fails_the_task_whose_tool_is_not_locked_and_runs_the_others() {
    let workspace = unlocked_workspace();
    let run = workspace.urepo(&["task", "run", "build", "--json"]);
    assert_eq!(run.status, 1, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let state_of = |address: &str| {
        document["tasks"]
            .as_array()
            .expect("a list of tasks")
            .iter()
            .find(|task| task["task"] == address)
            .map(|task| task["state"].clone())
    };
    assert_eq!(state_of("a:build"), Some("failed".into()));
    assert_eq!(state_of("b:build"), Some("ran".into()));
}

#[test]
fn a_run_fails_the_task_whose_locked_tool_cannot_be_installed_and_runs_the_others() {
    let workspace = unlocked_workspace();
    let mut lock = "v = 1\n".to_owned();
    for platform in [
        "linux-x86_64",
        "linux-aarch64",
        "macos-x86_64",
        "macos-aarch64",
        "windows-x86_64",
        "windows-aarch64",
    ] {
        lock.push_str(&format!(
            "\n[tools.node.\"24.18.0\".{platform}]\nurl = \"https://example.test/node.tar.gz\"\nhash = \"sha256:{}\"\n",
            "c".repeat(64)
        ));
    }
    workspace.write(".urepo/urepo.lock", &lock);
    let run = workspace.urepo(&["task", "run", "build"]);
    assert_eq!(run.status, 1, "{}", run.stderr);
    assert!(
        run.stdout
            .contains("a tool cannot be installed: cannot download node 24.18.0 from https://example.test/node.tar.gz"),
        "{}",
        run.stdout
    );
    assert!(
        run.stdout.lines().any(
            |line| line.starts_with("b:build") && line.split_whitespace().nth(1) == Some("ran")
        ),
        "{}",
        run.stdout
    );
}

#[test]
fn why_a_task_waits_names_what_already_changed_and_what_decides_the_rest() {
    let workspace = running_workspace();
    workspace.urepo(&["task", "run", "build"]);
    workspace.write("lib/in.txt", "two\n");
    workspace.write("app/in.txt", "two\n");
    let run = workspace.urepo(&["task", "why", "app:build", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    assert_eq!(document["state"], "waiting");
    assert_eq!(document["files"][0]["path"], "app/in.txt", "{document}");
    assert!(
        document["changes"]
            .as_array()
            .expect("a list of changes")
            .iter()
            .all(|change| !change["field"]
                .as_str()
                .unwrap_or_default()
                .starts_with("after")),
        "{document}"
    );
    let text = workspace.urepo(&["task", "why", "app:build"]);
    assert!(
        text.stdout
            .contains("after and images wait for the outputs of lib:build"),
        "{}",
        text.stdout
    );
}

/// A workspace that is no git repository ignores nothing, so the files a
/// task writes are in its project's tree; they are still not its inputs.
#[test]
fn a_task_whose_outputs_git_does_not_ignore_is_current_on_its_second_run() {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.build]\nrun = \"mkdir -p out && cp in.txt out/copy.txt\"\noutputs = [\"out/**\"]\n",
    );
    workspace.write("a/in.txt", "one\n");
    assert_eq!(workspace.urepo(&["task", "run", "build", "a"]).status, 0);
    let second = workspace.urepo(&["task", "run", "build", "a", "--json"]);
    let document: serde_json::Value = serde_json::from_str(&second.stdout).expect("one document");
    assert_eq!(document["tasks"][0]["state"], "current", "{document}");
}

#[test]
fn task_list_says_which_tasks_ci_runs_and_whether_it_records_them() {
    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "a/urepo.toml",
        r#"[project]
name = "a"

[task.install]
run   = "true"
local = true

[task.build]
run     = "true"
outputs = ["out"]

[task.show]
run   = "true"
cache = false

[task.deploy]
run     = "true"
confirm = "Deploy?"
"#,
    );
    let run = workspace.urepo(&["task", "list", "a", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document: serde_json::Value = serde_json::from_str(&run.stdout).expect("one document");
    let rows: Vec<String> = document["tasks"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|task| format!("{} ci={} cache={}", task["task"], task["ci"], task["cache"]))
        .collect();
    assert_eq!(
        rows,
        [
            r#""a:build" ci=true cache=true"#,
            r#""a:deploy" ci=false cache=true"#,
            r#""a:install" ci=false cache=true"#,
            r#""a:show" ci=true cache=false"#,
        ]
    );
    let text = workspace.urepo(&["task", "list", "a"]);
    let column: Vec<&str> = text
        .stdout
        .lines()
        .skip(1)
        .take(4)
        .map(|line| line.split_whitespace().nth(2).expect("a ci column"))
        .collect();
    assert_eq!(
        column,
        ["cached", "no", "no", "uncached"],
        "{}",
        text.stdout
    );
}

/// `SIGTERM` while a task runs stops its processes, names it, and ends with
/// status 143, the output it wrote shown after `did not finish`.
#[cfg(unix)]
#[test]
fn sigterm_stops_the_running_task_names_it_and_exits_143() {
    use std::io::{BufRead as _, BufReader, Read as _};
    use std::process::{Command, Stdio};
    use std::time::{Duration, Instant};

    let workspace = Workspace::with_root(EMPTY_ROOT);
    workspace.write(
        "a/urepo.toml",
        "[project]\nname = \"a\"\n\n[task.slow]\nrun = \"echo waiting; echo $$ > pid; sleep 30\"\ncache = false\n",
    );
    let mut child = workspace
        .command(Path::new("."), &["task", "run", "slow"])
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("urepo starts");
    let mut stderr = BufReader::new(child.stderr.take().expect("a pipe"));
    let mut seen = String::new();
    while !seen.contains("a:slow  started") {
        assert!(
            stderr.read_line(&mut seen).expect("stderr reads") > 0,
            "{seen}"
        );
    }
    let task_shell = workspace.path().join("a/pid");
    let started = Instant::now();
    while !task_shell.exists() {
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "the task never started"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
    // The line the task wrote before its pid reaches urepo through a pipe.
    std::thread::sleep(Duration::from_millis(300));
    let killed = Command::new("kill")
        .args(["-TERM", &child.id().to_string()])
        .status()
        .expect("kill runs");
    assert!(killed.success());
    stderr.read_to_string(&mut seen).expect("stderr reads");
    let status = child.wait().expect("urepo ends");
    assert_eq!(status.code(), Some(143), "{seen}");
    assert!(
        seen.contains("a:slow  did not finish\na:slow | waiting\n"),
        "{seen}"
    );
    assert!(
        seen.contains("error: SIGTERM stopped the run while these tasks were running: a:slow"),
        "{seen}"
    );
    let shell = std::fs::read_to_string(&task_shell).expect("the pid");
    let gone = Instant::now();
    loop {
        let alive = Command::new("kill")
            .args(["-0", shell.trim()])
            .stderr(Stdio::null())
            .status()
            .expect("kill runs");
        if !alive.success() {
            break;
        }
        assert!(
            gone.elapsed() < Duration::from_secs(10),
            "the task kept running"
        );
        std::thread::sleep(Duration::from_millis(20));
    }
}
