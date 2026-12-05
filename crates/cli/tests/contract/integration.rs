//! The golden files of the outputs that need two tracks. They belong to the integrator.

use super::*;
use crate::support::stand_ins::tools::{entry, prepare_home};

#[test]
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
fn check_ok() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("init");
    expect(&repo, "check-ok", 0);
}

#[test]
fn check_problems() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    install_in(&repo, &repo.outside().join("home"));
    repo.commit("init");
    repo.write(
        "urepo.toml",
        concat!(
            "name         = \"acme\"\n",
            "urepo        = \"202612.5.0\"\n",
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

/// The deploy job runs on a new runner, whose cache holds no build and no
/// result of a task, so the build of `8d2c7f0` is gone.
#[test]
fn deploy_build_is_gone() {
    let repo = c_in_qa();
    request_and_play(&repo, "c@prod");
    let runner = repo.outside().join("runner");
    prepare_home(&repo, &runner);
    let runner = runner.display().to_string();
    let mut variables = support::DEPLOY_JOB.to_vec();
    variables.push(("HOME", &runner));
    expect_with(&repo, "deploy-build-is-gone", 0, &variables);
    assert_eq!(
        repo.calls_of("npm run build").len(),
        3,
        "{:?}",
        repo.calls()
    );
}

/// A pin whose version the lock does not have: `node`, called by its name
/// through `~/.urepo/bin` inside the repository, fails with the fix and
/// never writes the lock.
#[test]
fn tool_not_in_the_lock() {
    let repo = Repo::acme();
    let home = repo.outside().join("home");
    install_in(&repo, &home);
    let lock = repo.read("urepo.lock");
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24.19.0\"");
    let expected = support::read_golden(GOLDEN, "tool-not-in-the-lock.txt").remove(0);
    let (status, printed) = entry(
        &repo,
        &home,
        &repo.root(),
        &expected.program,
        &expected.arguments,
    );
    assert_eq!(printed, expected.output);
    assert_eq!(status, 1);
    assert_eq!(
        repo.read("urepo.lock"),
        lock,
        "a name never changes the lock"
    );
}

/// A project whose build names `{environment}` gets one build for each
/// environment, and `urepo list` says so.
#[test]
fn list_a_each_environment() {
    let mut repo = Repo::acme();
    repo.replace(
        "urepo.toml",
        "[project.a]\ndeploy = \"railway\"\n",
        "[project.a]\ndeploy = \"fly\"\n",
    );
    repo.append(
        "urepo.toml",
        "\n[deploy.fly]\nbuild = \"docker build -t a:{environment} {context}\"\nrun   = \"fly deploy --image a:{environment}\"\n",
    );
    repo.commit("fly");
    assert_eq!(repo.urepo(&["run"]).status, 0);
    expect(&repo, "list-a-each-environment", 0);
}

/// With `--json`, a failure of each command prints as JSON on standard
/// output, with its fix, and nothing on standard error. The exit status
/// stays.
#[test]
fn a_failure_of_each_command_prints_as_json() {
    let mut repo = Repo::acme();
    repo.replace("urepo.toml", "node   = \"24.18.0\"", "node   = \"24\"");
    repo.commit("broken");
    let nowhere = Repo::nowhere();
    let outside = nowhere.outside().join("nowhere");
    let cases: [(&Repo, &Path, &[&str], i32); 10] = [
        (&repo, &repo.root(), &["run", "--json"], 2),
        (&repo, &repo.root(), &["list", "--json"], 2),
        (&repo, &repo.root(), &["up", "a", "--json"], 2),
        (&repo, &repo.root(), &["down", "--json"], 2),
        (&repo, &repo.root(), &["deploy", "--json"], 2),
        (&repo, &repo.root(), &["init", "--json"], 2),
        (&repo, &repo.root(), &["install", "--json"], 2),
        (&nowhere, &outside, &["check", "--json"], 2),
        (&repo, &repo.root(), &["run", "--bogus", "--json"], 2),
        (&repo, &repo.root(), &["build", "--json"], 2),
    ];
    for (repo, folder, words, status) in cases {
        let run = repo.run_in(folder, words, &[]);
        assert_eq!(run.status, status, "urepo {words:?}: {}", run.both());
        assert!(
            run.err.is_empty(),
            "urepo {words:?} writes to standard error: {}",
            run.err
        );
        let printed: Value = serde_json::from_str(&run.out).unwrap_or_else(|error| {
            panic!("urepo {words:?} prints no JSON ({error}): {}", run.out)
        });
        let first = &printed["problems"][0];
        assert!(first["problem"].is_string(), "urepo {words:?}: {printed}");
        assert!(
            !first["fix"].as_str().unwrap_or_default().is_empty(),
            "urepo {words:?} names no fix: {printed}"
        );
    }
    let run = repo.urepo(&["list", "--json"]);
    let printed: Value = serde_json::from_str(&run.out).expect("JSON");
    assert_eq!(printed["problems"][0]["file"], "urepo.toml");
    assert!(printed["problems"][0]["line"].is_u64(), "{printed}");
}

/// `--all` runs a cached task, and says so.
#[test]
fn run_reason_all() {
    let repo = Repo::acme();
    assert_eq!(repo.urepo(&["run", "c:test"]).status, 0);
    expect(&repo, "run-reason-all", 0);
}
