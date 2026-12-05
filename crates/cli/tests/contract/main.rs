//! Contract C3: the words on the screen.
//!
//! Each file in `golden/` holds one output that a person can see, written
//! by hand from the design. Each test here sets up the situation of one
//! file, runs the real `urepo`, and compares what it prints, byte for byte,
//! with each time as `#s`, each local port as `#`, and each commit as the
//! design names it. A test whose command is not built yet is ignored with
//! the workstream that builds it. `README.md` lists the files whose words
//! are not the design's own.
//!
//! The module `file` holds the errors of contract C2 that need the projects
//! of a repository. Their golden files are in
//! `crates/core/tests/file_errors`.

#![cfg(unix)]
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the test makes a real repository, starts the real urepo, and serves a simulated GitHub"
)]

mod file;
#[expect(dead_code, reason = "each test target uses a part of the support")]
#[path = "../support/mod.rs"]
mod support;

use std::path::Path;

use serde_json::Value;

use crate::support::Repo;

/// The folder of the golden files, relative to the package.
const GOLDEN: &str = "tests/contract/golden";

/// The projects of `acme`.
const PROJECTS: [&str; 4] = ["a", "b", "c", "d"];

/// The projects of `acme` that are deployed.
const DEPLOYED: [&str; 3] = ["a", "b", "c"];

/// The environments of `acme`.
const ENVIRONMENTS: [&str; 3] = ["dev", "qa", "prod"];

/// Runs each command of the golden file `name` at the root of `repo`, and
/// checks what it prints and that it exits with `status`.
fn expect(repo: &Repo, name: &str, status: i32) {
    expect_in(repo, &repo.root(), name, status, &[]);
}

/// The same, with `variables`.
fn expect_with(repo: &Repo, name: &str, status: i32, variables: &[(&str, &str)]) {
    expect_in(repo, &repo.root(), name, status, variables);
}

/// The same, in `folder`.
fn expect_in(repo: &Repo, folder: &Path, name: &str, status: i32, variables: &[(&str, &str)]) {
    for expected in support::read_golden(GOLDEN, &format!("{name}.txt")) {
        assert_eq!(expected.program, "urepo", "{name}.txt runs urepo");
        let words = repo.real_words(&expected);
        let words: Vec<&str> = words.iter().map(String::as_str).collect();
        let run = repo.run_in(folder, &words, variables);
        assert_eq!(
            run.both(),
            repo.shown(&expected.output),
            "urepo {} does not print what {name}.txt holds",
            expected.arguments.join(" ")
        );
        assert_eq!(
            run.status,
            status,
            "urepo {} exits with {}",
            expected.arguments.join(" "),
            run.status
        );
    }
}

/// Runs the command of the golden file `name`, which prints JSON, and
/// checks that it prints the same value, with each `seconds` as 0.
fn expect_json(repo: &Repo, name: &str) {
    for expected in support::read_golden(GOLDEN, &format!("{name}.txt")) {
        let run = repo.urepo(&expected.words());
        assert_eq!(
            run.status, 0,
            "urepo {:?} failed:\n{}",
            expected.arguments, run.err
        );
        let printed: Value = serde_json::from_str(&run.out)
            .unwrap_or_else(|error| panic!("urepo prints no JSON ({error}):\n{}", run.out));
        let wanted: Value = serde_json::from_str(&repo.shown(&expected.output))
            .unwrap_or_else(|error| panic!("{name}.txt holds no JSON: {error}"));
        assert_eq!(
            without_seconds(printed),
            without_seconds(wanted),
            "urepo {} does not print what {name}.txt holds",
            expected.arguments.join(" ")
        );
    }
}

/// `value` with each number at the key `seconds` as 0.
fn without_seconds(value: Value) -> Value {
    match value {
        Value::Object(map) => Value::Object(
            map.into_iter()
                .map(|(key, value)| {
                    let value = if key == "seconds" && value.is_number() {
                        Value::from(0)
                    } else {
                        without_seconds(value)
                    };
                    (key, value)
                })
                .collect(),
        ),
        Value::Array(values) => Value::Array(values.into_iter().map(without_seconds).collect()),
        other => other,
    }
}

/// `acme` as the example starts: every environment runs commit `8d2c7f0`
/// of each project, and each task ran one time.
fn started() -> Repo {
    let repo = Repo::acme();
    let run = repo.urepo(&["run"]);
    assert_eq!(run.status, 0, "{}", run.both());
    let sha = repo.head();
    repo.github.mark(&sha, &PROJECTS);
    for project in DEPLOYED {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    repo
}

/// Plays the deploy job for `address` at the commit of the newest
/// request, or with `arguments` when there is no request.
fn play(repo: &Repo, arguments: &[&str]) -> String {
    let run = repo.deploy_job(arguments);
    assert_eq!(
        run.status,
        0,
        "the deploy job {arguments:?} failed:\n{}",
        run.both()
    );
    run.out
}

/// Requests `address` from a laptop, and plays the deploy job of it.
fn request_and_play(repo: &Repo, address: &str) {
    let run = repo.urepo(&["deploy", address]);
    assert_eq!(run.status, 0, "{}", run.both());
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    play(repo, &["deploy", address, "--commit", &commit]);
}

/// Step 1 of the example: `c` changed in `3e1f0c2`, which `dev` runs.
fn after_change_to_c() -> Repo {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    play(&repo, &["deploy", "all@dev"]);
    repo
}

/// Step 2 of the example: `qa` runs `3e1f0c2` of `c`, and `prod` does not.
fn c_in_qa() -> Repo {
    let repo = after_change_to_c();
    request_and_play(&repo, "c@qa");
    repo
}

/// Gives `a` a database and itself as services, with a Compose file.
fn with_services(repo: &mut Repo) {
    repo.write(
        "a/compose.yaml",
        "services:\n  a:\n    image: acme/a\n    ports:\n      - \"${UREPO_PORT_A_A}:8000\"\n  db:\n    image: postgres:18\n    ports:\n      - \"${UREPO_PORT_A_DB}:5432\"\n",
    );
    repo.append(
        "urepo.toml",
        "\n[project.a.services]\ncompose = \"compose.yaml\"\nports   = [\"a\", \"db\"]\n",
    );
    repo.commit("services");
}

// Help ------------------------------------------------------------------------

#[test]
fn help() {
    let repo = Repo::acme();
    expect(&repo, "help", 0);
    let help = support::read_golden(GOLDEN, "help.txt").remove(0).output;
    for words in [&[][..], &["--help"], &["-h"]] {
        assert_eq!(
            repo.urepo(words).out,
            help,
            "urepo {words:?} prints the help"
        );
    }
}

#[test]
fn version() {
    let repo = Repo::nowhere();
    expect(&repo, "version", 0);
}

#[test]
fn run_help() {
    expect(&Repo::acme(), "run-help", 0);
}

#[test]
fn list_help() {
    expect(&Repo::acme(), "list-help", 0);
}

#[test]
#[ignore = "S1: not built yet"]
fn up_help() {
    expect(&Repo::acme(), "up-help", 0);
}

#[test]
#[ignore = "S1: not built yet"]
fn down_help() {
    expect(&Repo::acme(), "down-help", 0);
}

#[test]
fn deploy_help() {
    expect(&Repo::acme(), "deploy-help", 0);
}

#[test]
#[ignore = "S1: not built yet"]
fn init_help() {
    expect(&Repo::acme(), "init-help", 0);
}

#[test]
#[ignore = "S1: not built yet"]
fn install_help() {
    expect(&Repo::acme(), "install-help", 0);
}

#[test]
#[ignore = "S1: not built yet"]
fn check_help() {
    expect(&Repo::acme(), "check-help", 0);
}

// The example of the design ---------------------------------------------------

#[test]
#[ignore = "S1: not built yet"]
fn init_new_repository() {
    let repo = Repo::acme_without_file();
    expect(&repo, "init-new-repository", 0);
    assert!(repo.root().join("urepo.toml").is_file());
    assert!(repo.root().join(".github/workflows/check.yml").is_file());
}

#[test]
fn list() {
    expect(&started(), "list", 0);
}

#[test]
fn run_after_change_to_c() {
    let repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    expect(&repo, "run-after-change-to-c", 0);
}

#[test]
fn deploy_after_change_to_c() {
    expect(&after_change_to_c(), "deploy-after-change-to-c", 0);
}

#[test]
fn deploy_c_to_qa_and_prod() {
    let repo = after_change_to_c();
    let mut environments = ["qa", "prod"].into_iter();
    for expected in support::read_golden(GOLDEN, "deploy-c-to-qa-and-prod.txt") {
        let run = repo.urepo(&expected.words());
        assert_eq!(run.both(), repo.shown(&expected.output));
        assert_eq!(run.status, 0);
        let environment = environments.next().expect("two requests");
        let commit = repo
            .github
            .requested_commit()
            .expect("a request names its commit");
        play(
            &repo,
            &["deploy", &format!("c@{environment}"), "--commit", &commit],
        );
    }
}

#[test]
fn run_after_change_to_a_and_d() {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    assert_eq!(repo.urepo(&["run", "test"]).status, 0);
    repo.commit("3e1f0c2");
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    expect(&repo, "run-after-change-to-a-and-d", 0);
}

/// Step 3 of the example: `a` and `d` changed in `7b9d4a5`, which `dev`
/// runs for `a` and `b`.
fn after_change_to_a_and_d() -> Repo {
    let mut repo = c_in_qa();
    request_and_play(&repo, "c@prod");
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    let sha = repo.commit("7b9d4a5");
    repo.github.mark(&sha, &PROJECTS);
    play(&repo, &["deploy", "all@dev"]);
    repo
}

#[test]
#[ignore = "E4: not built yet"]
fn deploy_after_change_to_a_and_d() {
    expect(
        &after_change_to_a_and_d(),
        "deploy-after-change-to-a-and-d",
        0,
    );
}

#[test]
#[ignore = "E4: not built yet"]
fn deploy_a_to_qa_and_prod() {
    let repo = after_change_to_a_and_d();
    for expected in support::read_golden(GOLDEN, "deploy-a-to-qa-and-prod.txt") {
        let run = repo.urepo(&expected.words());
        assert_eq!(run.both(), repo.shown(&expected.output));
        assert_eq!(run.status, 0);
        if let [_, address] = expected.words().as_slice() {
            let commit = repo
                .github
                .requested_commit()
                .expect("a request names its commit");
            play(&repo, &["deploy", address, "--commit", &commit]);
        }
    }
}

#[test]
fn run_after_change_to_b() {
    let mut repo = started();
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    assert_eq!(repo.urepo(&["run", "test"]).status, 0);
    repo.commit("7b9d4a5");
    repo.append("b/app.py", "\n\ndef empty():\n    return invoice([])\n");
    expect(&repo, "run-after-change-to-b", 0);
}

#[test]
#[ignore = "E4: not built yet"]
fn deploy_b_to_qa() {
    let mut repo = after_change_to_a_and_d();
    request_and_play(&repo, "a@qa");
    request_and_play(&repo, "a@prod");
    repo.append("b/app.py", "\n\ndef empty():\n    return invoice([])\n");
    let sha = repo.commit("a4c2e88");
    repo.github.mark(&sha, &PROJECTS);
    play(&repo, &["deploy", "all@dev"]);
    expect(&repo, "deploy-b-to-qa", 0);
}

// The commands ----------------------------------------------------------------

/// `acme` where `a` and `b` run `7b9d4a5` and `a4c2e88` as in the section
/// "What is live", recorded as the forge holds them.
fn live() -> Repo {
    let mut repo = started();
    let start = repo.head();
    repo.append("c/index.html", "<p>new</p>\n");
    let c = repo.commit("3e1f0c2");
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    let a = repo.commit("7b9d4a5");
    repo.append("b/app.py", "\n\ndef empty():\n    return invoice([])\n");
    let b = repo.commit("a4c2e88");
    for sha in [&c, &a, &b] {
        repo.github.mark(sha, &PROJECTS);
    }
    for environment in ENVIRONMENTS {
        repo.github.deployed("a", environment, &a);
        repo.github.deployed("c", environment, &c);
    }
    repo.github.deployed("b", "dev", &b);
    for environment in ["qa", "prod"] {
        repo.github.deployed("b", environment, &start);
    }
    repo
}

#[test]
fn deploy_status() {
    expect(&live(), "deploy-status", 0);
}

#[test]
fn list_a() {
    expect(&started(), "list-a", 0);
}

#[test]
fn run_docs_is_a_project_and_a_task() {
    let mut repo = Repo::acme();
    repo.write(
        "docs/package.json",
        r#"{"name": "docs", "scripts": {"docs": "vitepress build"}}"#,
    );
    repo.commit("5d0e3a1");
    expect(&repo, "run-docs-is-a-project-and-a-task", 2);
}

#[test]
fn run_dry_run() {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    assert_eq!(repo.urepo(&["run", "test"]).status, 0);
    repo.commit("3e1f0c2");
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    expect(&repo, "run-dry-run", 0);
}

#[test]
fn run_failed() {
    let repo = started();
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.fail("d");
    expect(&repo, "run-failed", 1);
}

#[test]
fn run_install_failed() {
    let repo = started();
    repo.replace(
        "d/pyproject.toml",
        "[project]\n",
        "[project]\ndependencies = [\"tax-rates==9.9\"]\n",
    );
    repo.fail("d");
    expect(&repo, "run-install-failed", 1);
}

#[test]
#[ignore = "E9: not built yet"]
fn up_a() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let expected = support::read_golden(GOLDEN, "up-a.txt").remove(0);
    let printed = repo.until_lines(&repo.root(), &expected.words(), 2);
    assert_eq!(printed, repo.shown(&expected.output));
}

#[test]
#[ignore = "S1: not built yet"]
fn init_update() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("init");
    repo.replace(
        "urepo.toml",
        "environments = [\"dev\", \"qa\", \"prod\"]",
        "environments = [\"dev\", \"qa\", \"staging\", \"prod\"]",
    );
    expect(&repo, "init-update", 0);
}

/// `urepo install` in `home`, which must pass.
fn install_in(repo: &Repo, home: &Path) {
    let home = home.display().to_string();
    let run = repo.urepo_with(&["install"], &[("HOME", &home)]);
    assert_eq!(run.status, 0, "{}", run.both());
}

/// This test downloads the real tools.
#[test]
#[ignore = "K7: not built yet"]
fn install() {
    let mut repo = Repo::acme();
    // A laptop that ran the tasks of a and b has python and uv.
    repo.replace("urepo.toml", "node   = \"24.18.0\"\n", "");
    install_in(&repo, &repo.outside().join("home"));
    // A second laptop pins node, and commits the lock.
    repo.replace("urepo.toml", "[tools]\n", "[tools]\nnode   = \"24.18.0\"\n");
    let other = repo.outside().join("other-home");
    std::fs::create_dir_all(&other).expect("a folder is made");
    install_in(&repo, &other);
    repo.commit("node");
    expect(&repo, "install", 0);
}

#[test]
#[ignore = "S1: not built yet"]
fn check_workflow_behind() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("init");
    repo.replace(
        "urepo.toml",
        "environments = [\"dev\", \"qa\", \"prod\"]",
        "environments = [\"dev\", \"qa\", \"staging\", \"prod\"]",
    );
    expect(&repo, "check-workflow-behind", 1);
}

#[test]
#[ignore = "K3: not built yet"]
fn check_summary_with_shards() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[project.a.task.test]\nrun    = \"uv run --locked pytest\"\nshards = 2\n",
    );
    repo.write("uv.lock", "version = 1\nrevision = 3\n\n[[package]]\nname = \"pytest-split\"\nversion = \"0.10.0\"\nsource = { registry = \"https://pypi.org/simple\" }\n");
    repo.commit("shards");
    assert_eq!(repo.urepo(&["run"]).status, 0);
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    expect(&repo, "check-summary-with-shards", 0);
}

// What the design says in prose -----------------------------------------------

#[test]
fn run_reason_command_changed() {
    let repo = started();
    repo.append(
        "urepo.toml",
        "\n[project.c.task]\ntest = \"npm run test -- --passWithNoTests\"\n",
    );
    expect(&repo, "run-reason-command-changed", 0);
}

#[test]
fn run_reason_tool_is_new() {
    let repo = started();
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    expect(&repo, "run-reason-tool-is-new", 0);
}

#[test]
fn run_reason_task_it_waits_for() {
    let mut repo = started();
    repo.append(
        "urepo.toml",
        "\n[project.c.task.test]\nrun   = \"npm run test\"\nafter = [\"build\"]\n",
    );
    repo.commit("after");
    assert_eq!(repo.urepo(&["run", "c:test"]).status, 0);
    repo.append(
        "urepo.toml",
        "\n[project.c.task.build]\nrun = \"npm run build -- --minify\"\n",
    );
    expect(&repo, "run-reason-task-it-waits-for", 0);
}

#[test]
fn run_reason_key_changed() {
    let repo = started();
    repo.append(
        "urepo.toml",
        "\n[project.c.task.test]\noutputs = [\"coverage\"]\n",
    );
    expect(&repo, "run-reason-key-changed", 0);
}

#[test]
fn run_reason_tool_no_longer_pinned() {
    let repo = started();
    repo.replace("urepo.toml", "node   = \"24.18.0\"\n", "");
    expect(&repo, "run-reason-tool-no-longer-pinned", 0);
}

#[test]
fn run_reason_no_cached_result() {
    let repo = started();
    std::fs::remove_dir_all(repo.outside().join("home/.urepo/cache/tasks"))
        .expect("the results are removed");
    expect(&repo, "run-reason-no-cached-result", 0);
}

#[test]
fn run_reason_runs_each_time() {
    let repo = started();
    expect(&repo, "run-reason-runs-each-time", 0);
}

#[test]
fn run_reason_variable_changed() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[project.c.task.test]\nrun = \"npm run test\"\nenv = [\"CI\"]\n",
    );
    repo.commit("env");
    assert_eq!(repo.urepo_with(&["run"], &[("CI", "1")]).status, 0);
    expect_with(&repo, "run-reason-variable-changed", 0, &[("CI", "true")]);
}

#[test]
fn run_reason_first_run() {
    expect(&Repo::acme(), "run-reason-first-run", 0);
}

#[test]
fn run_unknown_word() {
    expect(&Repo::acme(), "run-unknown-word", 2);
}

#[test]
fn run_unknown_project() {
    expect(&Repo::acme(), "run-unknown-project", 2);
}

#[test]
fn run_unknown_task() {
    expect(&Repo::acme(), "run-unknown-task", 2);
}

#[test]
fn run_unknown_far_from_every_name() {
    expect(&Repo::acme(), "run-unknown-far-from-every-name", 2);
}

#[test]
#[ignore = "K3: not built yet"]
fn run_passed_on_a_retry() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[project.d.task.test]\nrun     = \"uv run --locked pytest\"\nretries = 1\n",
    );
    repo.commit("retries");
    assert_eq!(repo.urepo(&["run"]).status, 0);
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.flaky("d");
    expect(&repo, "run-passed-on-a-retry", 0);
}

#[test]
#[ignore = "E2: not built yet"]
fn run_shards_cannot_split() {
    let mut repo = Repo::acme();
    repo.append(
        "urepo.toml",
        "\n[project.a.task.test]\nrun    = \"uv run --locked pytest\"\nshards = 2\n",
    );
    repo.commit("shards");
    expect(&repo, "run-shards-cannot-split", 2);
}

#[test]
#[ignore = "K4: not built yet"]
fn run_cache_does_not_answer() {
    let repo = started();
    repo.append(
        "urepo.toml",
        "\n[cache]\nbucket   = \"s3://acme-cache\"\nendpoint = \"http://127.0.0.1:9\"\n",
    );
    repo.append("c/index.html", "<p>new</p>\n");
    expect_with(
        &repo,
        "run-cache-does-not-answer",
        0,
        &[
            ("AWS_ACCESS_KEY_ID", "acme"),
            ("AWS_SECRET_ACCESS_KEY", "acme"),
        ],
    );
}

#[test]
fn deploy_dry_run() {
    expect(&after_change_to_c(), "deploy-dry-run", 0);
}

#[test]
fn deploy_dry_run_held() {
    expect(&after_change_to_c(), "deploy-dry-run-held", 1);
}

#[test]
fn deploy_already_runs() {
    expect(&c_in_qa(), "deploy-already-runs", 0);
}

#[test]
fn deploy_all_to_qa() {
    expect(&after_change_to_c(), "deploy-all-to-qa", 0);
}

#[test]
fn deploy_refused_environment_before_never_ran_it() {
    let repo = after_change_to_c();
    expect(&repo, "deploy-refused-environment-before-never-ran-it", 1);
    assert!(repo.github.dispatches().is_empty(), "nothing is requested");
}

#[test]
fn deploy_refused_check_failed() {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark_states(
        &sha,
        &[
            ("a", "passed"),
            ("b", "passed"),
            ("c", "failed"),
            ("d", "passed"),
        ],
    );
    expect_with(
        &repo,
        "deploy-refused-check-failed",
        1,
        &support::DEPLOY_JOB,
    );
    assert_eq!(
        repo.github.deployments("c", "dev").len(),
        1,
        "c is not deployed"
    );
}

#[test]
#[ignore = "E4: not built yet"]
fn deploy_refused_check_of_a_needed_project_failed() {
    let mut repo = started();
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.append(
        "a/app.py",
        "\n\ndef with_tax(prices):\n    return total(prices) * 1.2\n",
    );
    let sha = repo.commit("7b9d4a5");
    repo.github.mark_states(
        &sha,
        &[
            ("a", "passed"),
            ("b", "passed"),
            ("c", "passed"),
            ("d", "failed"),
        ],
    );
    expect_with(
        &repo,
        "deploy-refused-check-of-a-needed-project-failed",
        1,
        &support::DEPLOY_JOB,
    );
}

#[test]
#[ignore = "K6: not built yet"]
fn deploy_refused_verify_failed() {
    let mut repo = started();
    repo.replace(
        "urepo.toml",
        "[project.c]\ndeploy = \"wrangler\"\n",
        "[project.c.deploy]\nuse    = \"wrangler\"\nverify = \"sh-task smoke {environment}\"\n",
    );
    repo.commit("verify");
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    play(&repo, &["deploy", "all@dev"]);
    repo.fail("acme");
    let run = repo.urepo(&["deploy", "c@qa"]);
    assert_eq!(run.status, 0, "{}", run.both());
    let failed = repo.deploy_job(&["deploy", "c@qa", "--commit", &sha]);
    assert_eq!(failed.status, 1, "{}", failed.both());
    repo.heal("acme");
    expect(&repo, "deploy-refused-verify-failed", 1);
}

#[test]
#[ignore = "E8: not built yet"]
fn deploy_refused_environment_accepts_other_branches() {
    let repo = after_change_to_c();
    repo.github.open("qa");
    expect(
        &repo,
        "deploy-refused-environment-accepts-other-branches",
        1,
    );
    assert!(repo.github.dispatches().is_empty(), "nothing is requested");
}

#[test]
#[ignore = "E8: not built yet"]
fn deploy_refused_request_from_a_branch() {
    let repo = after_change_to_c();
    expect_with(
        &repo,
        "deploy-refused-request-from-a-branch",
        1,
        &[
            ("GITHUB_ACTIONS", "true"),
            ("GITHUB_REF", "refs/heads/feature"),
            ("GITHUB_EVENT_NAME", "repository_dispatch"),
            (
                "GITHUB_WORKFLOW_REF",
                "acme/acme/.github/workflows/deploy.yml@refs/heads/feature",
            ),
        ],
    );
    assert_eq!(
        repo.github.deployments("c", "qa").len(),
        1,
        "qa is not deployed"
    );
}

/// `acme` where `qa` runs `3e1f0c2` of `c`, and `prod` waits for an
/// approval from `mara`.
fn approve_in_prod() -> Repo {
    let mut repo = Repo::acme();
    repo.append("urepo.toml", "\n[environment.prod]\napprove = [\"mara\"]\n");
    repo.commit("approve");
    let run = repo.urepo(&["run"]);
    assert_eq!(run.status, 0, "{}", run.both());
    let sha = repo.head();
    repo.relabel(&sha, "8d2c7f0");
    repo.github.mark(&sha, &PROJECTS);
    for project in DEPLOYED {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    play(&repo, &["deploy", "all@dev"]);
    request_and_play(&repo, "c@qa");
    repo
}

#[test]
#[ignore = "K6: not built yet"]
fn deploy_waits_for_approval() {
    let repo = approve_in_prod();
    repo.login("ann");
    let mut expected = support::read_golden(GOLDEN, "deploy-waits-for-approval.txt").into_iter();
    let request = expected.next().expect("the request");
    let run = repo.urepo(&request.words());
    assert_eq!(run.both(), repo.shown(&request.output));
    assert_eq!(run.status, 0);
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    let job = repo.run_in(
        &repo.root(),
        &["deploy", "c@prod", "--commit", &commit],
        &[
            support::DEPLOY_JOB[0],
            support::DEPLOY_JOB[1],
            support::DEPLOY_JOB[2],
            support::DEPLOY_JOB[3],
            ("GITHUB_ACTOR", "ann"),
        ],
    );
    assert_eq!(job.status, 0, "{}", job.both());
    let status = expected.next().expect("the status");
    let run = repo.urepo(&status.words());
    assert_eq!(run.both(), repo.shown(&status.output));
}

#[test]
#[ignore = "K6: not built yet"]
fn deploy_approve() {
    let repo = approve_in_prod();
    repo.login("ann");
    assert_eq!(repo.urepo(&["deploy", "c@prod"]).status, 0);
    repo.login("mara");
    expect(&repo, "deploy-approve", 0);
}

#[test]
#[ignore = "K6: not built yet"]
fn deploy_approve_refused() {
    let repo = approve_in_prod();
    repo.login("ann");
    assert_eq!(repo.urepo(&["deploy", "c@prod"]).status, 0);
    expect(&repo, "deploy-approve-refused", 1);
}

#[test]
#[ignore = "K6: not built yet"]
fn deploy_force() {
    let repo = after_change_to_c();
    expect(&repo, "deploy-force", 0);
    let dispatches = repo.github.dispatches();
    let request = dispatches
        .last()
        .expect("the deploy is requested")
        .to_string();
    assert!(request.contains("hotfix for the login page"), "{request}");
    assert!(request.contains("mara"), "{request}");
}

#[test]
fn deploy_status_failed() {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    repo.github.deployed("c", "dev", &sha);
    repo.github.deployment(
        "c",
        "qa",
        &sha,
        serde_json::json!({"build": "0b5e", "keep": ["c/dist"]}),
        &["in_progress", "failure"],
    );
    expect(&repo, "deploy-status-failed", 0);
}

/// `e` is a site that no environment runs yet, added in the commit that
/// every environment runs of `a`, `b`, and `c`.
#[test]
fn deploy_status_none() {
    let mut repo = Repo::acme();
    repo.write(
        "e/package.json",
        r#"{"name": "e", "private": true, "scripts": {"build": "vite build"}}"#,
    );
    repo.write("e/index.html", "<!doctype html>\n<title>e</title>\n");
    repo.append("urepo.toml", "\n[project.e]\ndeploy = \"wrangler\"\n");
    let sha = repo.commit("e");
    repo.relabel(&sha, "8d2c7f0");
    repo.github.mark(&sha, &["a", "b", "c", "d", "e"]);
    for project in DEPLOYED {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    expect(&repo, "deploy-status-none", 0);
}

#[test]
#[ignore = "K6: not built yet"]
fn deploy_rollback() {
    let repo = c_in_qa();
    request_and_play(&repo, "c@prod");
    expect(&repo, "deploy-rollback", 0);
}

#[test]
#[ignore = "K5: not built yet"]
fn deploy_build_is_gone() {
    let repo = c_in_qa();
    request_and_play(&repo, "c@prod");
    expect_with(&repo, "deploy-build-is-gone", 0, &support::DEPLOY_JOB);
    assert_eq!(
        repo.calls_of("npm run build").len(),
        3,
        "{:?}",
        repo.calls()
    );
}

#[test]
#[ignore = "K6: not built yet"]
fn deploy_run_failed() {
    let repo = after_change_to_c();
    let run = repo.urepo(&["deploy", "c@qa"]);
    assert_eq!(run.status, 0, "{}", run.both());
    repo.fail("c");
    expect_with(&repo, "deploy-run-failed", 1, &support::DEPLOY_JOB);
}

#[test]
#[ignore = "K8: not built yet"]
fn up_two_worktrees() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let other = repo.worktree("acme-2");
    let mut expected = support::read_golden(GOLDEN, "up-two-worktrees.txt").into_iter();
    let mut ports = Vec::new();
    for folder in [repo.root(), other] {
        let command = expected.next().expect("two commands");
        let raw = repo.until_lines_raw(&folder, &command.words(), 2);
        assert_eq!(repo.shown(&raw), repo.shown(&command.output));
        ports.push(support::ports(&raw));
    }
    assert_eq!(ports[0].len(), 2);
    assert!(
        ports[0].iter().all(|port| !ports[1].contains(port)),
        "two worktrees share a port: {ports:?}"
    );
}

#[test]
#[ignore = "E9: not built yet"]
fn down() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.until_lines(&repo.root(), &["up", "a"], 2);
    expect(&repo, "down", 0);
}

/// This test downloads the real tools.
#[test]
#[ignore = "K7: not built yet"]
fn install_new_pin() {
    let repo = Repo::acme();
    install_in(&repo, &repo.outside().join("home"));
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    expect(&repo, "install-new-pin", 0);
}

/// This test downloads the real tools.
#[test]
#[ignore = "K7: not built yet"]
fn install_lock_behind_in_ci() {
    let mut repo = Repo::acme();
    install_in(&repo, &repo.outside().join("home"));
    repo.commit("lock");
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    expect_with(&repo, "install-lock-behind-in-ci", 1, &support::CHECK_JOB);
    assert!(
        !repo.read("urepo.lock").contains("24.19.0"),
        "CI does not change the lock"
    );
}

#[test]
#[ignore = "K7: not built yet"]
fn tool_not_in_the_lock() {
    let repo = Repo::acme();
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    let expected = support::read_golden(GOLDEN, "tool-not-in-the-lock.txt").remove(0);
    let bin = repo.outside().join("home/.urepo/bin");
    let output = std::process::Command::new(bin.join(&expected.program))
        .args(&expected.arguments)
        .current_dir(repo.root())
        .env_clear()
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .env("HOME", repo.outside().join("home"))
        .output()
        .expect("the entry of node starts");
    let printed = format!(
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(printed, expected.output);
    assert!(
        !repo.root().join("urepo.lock").exists(),
        "a name never changes the lock"
    );
}

#[test]
#[ignore = "S1: not built yet"]
fn check_ok() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("init");
    expect(&repo, "check-ok", 0);
}

/// This test downloads the real tools.
#[test]
#[ignore = "K9: not built yet"]
fn check_problems() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    install_in(&repo, &repo.outside().join("home"));
    repo.commit("init");
    repo.write(
        "urepo.toml",
        concat!(
            "name         = \"acme\"\n",
            "urepo        = \"202701.1.0\"\n",
            "environments = [\"dev\", \"qa\", \"staging\", \"prod\"]\n",
            "\n",
            "[tools]\n",
            "node   = \"24.19.0\"\n",
            "python = \"3.11.14\"\n",
            "uv     = \"0.10.9\"\n",
            "\n",
            "[check]\n",
            "tasks = [\"build\", \"test\", \"lint\"]\n",
            "\n",
            "[project.a]\n",
            "deploy = \"railway\"\n",
            "needs  = [\"e\"]\n",
            "\n",
            "[project.b]\n",
            "deploy = \"railway\"\n",
            "\n",
            "[project.c]\n",
            "deploy = \"wrangler\"\n",
        ),
    );
    expect(&repo, "check-problems", 1);
}

#[test]
#[ignore = "E8: not built yet"]
fn init_writes_the_deploy_workflow() {
    let repo = Repo::acme();
    expect(&repo, "init-writes-the-deploy-workflow", 0);
    assert!(repo.root().join(".github/workflows/deploy.yml").is_file());
}

#[test]
#[ignore = "E1: not built yet"]
fn list_folded_workspaces() {
    expect(&Repo::fixture("large"), "list-folded-workspaces", 0);
}

#[test]
#[ignore = "E1: not built yet"]
fn list_engine() {
    expect(&Repo::fixture("large"), "list-engine", 0);
}

// The same views as JSON ------------------------------------------------------

#[test]
#[ignore = "S1: not built yet"]
fn list_json() {
    expect_json(&started(), "list-json");
}

#[test]
#[ignore = "S1: not built yet"]
fn list_a_json() {
    expect_json(&started(), "list-a-json");
}

#[test]
fn run_json() {
    let repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    expect_json(&repo, "run-json");
}

#[test]
#[ignore = "S1: not built yet"]
fn run_failed_json() {
    let repo = started();
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    repo.fail("d");
    let expected = support::read_golden(GOLDEN, "run-failed-json.txt").remove(0);
    let run = repo.urepo(&expected.words());
    assert_eq!(run.status, 1);
    let printed: Value = serde_json::from_str(&run.out).expect("urepo prints JSON");
    let wanted: Value = serde_json::from_str(&expected.output).expect("the golden file holds JSON");
    assert_eq!(without_seconds(printed), without_seconds(wanted));
}

#[test]
#[ignore = "S1: not built yet"]
fn deploy_json() {
    expect_json(&live(), "deploy-json");
}

#[test]
#[ignore = "S1: not built yet"]
fn deploy_request_json() {
    expect_json(&after_change_to_c(), "deploy-request-json");
}

#[test]
#[ignore = "E9: not built yet"]
fn up_json() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    let expected = support::read_golden(GOLDEN, "up-json.txt").remove(0);
    let printed = repo.until_lines(&repo.root(), &expected.words(), 4);
    let printed: Value = serde_json::from_str(&printed).expect("urepo prints JSON");
    let wanted: Value = serde_json::from_str(&repo.shown(&expected.output)).expect("JSON");
    assert_eq!(printed, wanted);
}

#[test]
#[ignore = "E9: not built yet"]
fn down_json() {
    let mut repo = Repo::acme();
    with_services(&mut repo);
    repo.until_lines(&repo.root(), &["up", "a"], 2);
    expect_json(&repo, "down-json");
}

#[test]
#[ignore = "S1: not built yet"]
fn init_json() {
    expect_json(&Repo::acme_without_file(), "init-json");
}

/// This test downloads the real tools.
#[test]
#[ignore = "K7: not built yet"]
fn install_json() {
    let mut repo = Repo::acme();
    repo.replace("urepo.toml", "node   = \"24.18.0\"\n", "");
    install_in(&repo, &repo.outside().join("home"));
    repo.replace("urepo.toml", "[tools]\n", "[tools]\nnode   = \"24.18.0\"\n");
    let other = repo.outside().join("other-home");
    std::fs::create_dir_all(&other).expect("a folder is made");
    install_in(&repo, &other);
    repo.commit("node");
    expect_json(&repo, "install-json");
}

#[test]
#[ignore = "S1: not built yet"]
fn check_json() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("init");
    repo.replace(
        "urepo.toml",
        "environments = [\"dev\", \"qa\", \"prod\"]",
        "environments = [\"dev\", \"qa\", \"staging\", \"prod\"]",
    );
    let expected = support::read_golden(GOLDEN, "check-json.txt").remove(0);
    let run = repo.urepo(&expected.words());
    let printed: Value = serde_json::from_str(&run.out).expect("urepo prints JSON");
    let wanted: Value = serde_json::from_str(&expected.output).expect("JSON");
    assert_eq!(printed, wanted);
}

/// Every golden file of this folder has a test above.
#[test]
fn every_golden_file_has_a_test() {
    let source = include_str!("main.rs");
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join(GOLDEN);
    for entry in std::fs::read_dir(folder).expect("the golden folder is there") {
        let name = entry.expect("an entry reads").file_name();
        let name = name.to_string_lossy();
        let stem = name.trim_end_matches(".txt");
        assert!(
            source.contains(&format!("\"{stem}\"")) || source.contains(&format!("\"{name}\"")),
            "{name} has no test"
        );
    }
}
