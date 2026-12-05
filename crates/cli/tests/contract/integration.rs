//! The golden files of the outputs that need two tracks. They belong to the integrator.

use super::*;

#[test]
#[ignore = "integration: needs P3, C1, and L1"]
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
#[ignore = "integration: needs T1 and P2"]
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
#[ignore = "integration: needs P3, C1, and L1"]
fn check_ok() {
    let mut repo = Repo::acme();
    assert_eq!(repo.urepo(&["init"]).status, 0);
    repo.commit("init");
    expect(&repo, "check-ok", 0);
}

/// This test downloads the real tools.
#[test]
#[ignore = "integration: needs P3, C1, and L1"]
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
#[ignore = "integration: needs P3, C1, and L1"]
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

#[test]
#[ignore = "integration: needs D2 and T1"]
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
