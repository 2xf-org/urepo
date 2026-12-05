//! Contract C3: the words on the screen.
//!
//! Each file in `golden/` holds one output that a person can see, written
//! by hand from the design. Each test here sets up the situation of one
//! file, runs the real `urepo`, and compares what it prints, byte for byte,
//! with each time as `#s`, each local port as `#`, and each commit as the
//! design names it. A test whose command is not built yet is ignored with
//! the step of the plan that builds it, or with `integration` and the steps
//! that it needs. Each track keeps its tests in its own file. `README.md`
//! lists the files whose words are not the design's own.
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

mod checks;
mod deploys;
mod file;
mod integration;
mod projects;
mod services;
#[expect(dead_code, reason = "each test target uses a part of the support")]
#[path = "../support/mod.rs"]
mod support;
mod tasks;
mod tools;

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
fn up_help() {
    expect(&Repo::acme(), "up-help", 0);
}

#[test]
fn down_help() {
    expect(&Repo::acme(), "down-help", 0);
}

#[test]
fn deploy_help() {
    expect(&Repo::acme(), "deploy-help", 0);
}

#[test]
fn init_help() {
    expect(&Repo::acme(), "init-help", 0);
}

#[test]
fn install_help() {
    expect(&Repo::acme(), "install-help", 0);
}

#[test]
fn check_help() {
    expect(&Repo::acme(), "check-help", 0);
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

/// `urepo install` in `home`, which must pass.
fn install_in(repo: &Repo, home: &Path) {
    let home = home.display().to_string();
    let run = repo.urepo_with(&["install"], &[("HOME", &home)]);
    assert_eq!(run.status, 0, "{}", run.both());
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

/// Every golden file of this folder has a test above.
#[test]
fn every_golden_file_has_a_test() {
    let source = [
        include_str!("main.rs"),
        include_str!("checks.rs"),
        include_str!("deploys.rs"),
        include_str!("integration.rs"),
        include_str!("projects.rs"),
        include_str!("services.rs"),
        include_str!("tasks.rs"),
        include_str!("tools.rs"),
    ]
    .concat();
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
