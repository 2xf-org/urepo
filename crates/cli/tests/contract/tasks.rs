//! The golden files of `urepo run`. They belong to track T.

use super::*;

#[test]
fn run_after_change_to_c() {
    let repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    expect(&repo, "run-after-change-to-c", 0);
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
#[ignore = "T1: shards are not built yet"]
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
fn run_reason_not_from_this_task() {
    let repo = started();
    repo.write("c/dist/notes.txt", "mine\n");
    expect(&repo, "run-reason-not-from-this-task", 0);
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
#[ignore = "T1: retries are not built yet"]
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
#[ignore = "T2: the bucket is not built yet"]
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

/// The JSON of `--dry-run` has the workspace of each task, and its shard,
/// so the check workflow plans one job for each workspace and each shard.
#[test]
fn run_dry_run_json() {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    assert_eq!(repo.urepo(&["run", "test"]).status, 0);
    repo.commit("3e1f0c2");
    repo.append("d/prices.py", "\n\nTAX = 0.2\n");
    expect_json(&repo, "run-dry-run-json");
}

#[test]
fn run_json() {
    let repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    expect_json(&repo, "run-json");
}

#[test]
#[ignore = "T1: the JSON of a failed run is not built yet"]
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
