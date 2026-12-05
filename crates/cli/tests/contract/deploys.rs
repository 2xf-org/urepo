//! The golden files of `urepo deploy`. They belong to track D.

use super::*;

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
#[ignore = "D3/E4: needs the registry of GitHub, which D1 adds"]
fn deploy_after_change_to_a_and_d() {
    expect(
        &after_change_to_a_and_d(),
        "deploy-after-change-to-a-and-d",
        0,
    );
}

#[test]
#[ignore = "D3/E4: needs the registry of GitHub, which D1 adds"]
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
#[ignore = "D3/E4: needs the registry of GitHub, which D1 adds"]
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

#[test]
fn deploy_status() {
    expect(&live(), "deploy-status", 0);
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
fn deploy_all_nothing_behind() {
    expect(&started(), "deploy-all-nothing-behind", 0);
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
#[ignore = "D2: verify is not built yet"]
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

#[test]
#[ignore = "D2: approvals are not built yet"]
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
#[ignore = "D2: approvals are not built yet"]
fn deploy_approve() {
    let repo = approve_in_prod();
    repo.login("ann");
    assert_eq!(repo.urepo(&["deploy", "c@prod"]).status, 0);
    repo.login("mara");
    expect(&repo, "deploy-approve", 0);
}

#[test]
#[ignore = "D2: approvals are not built yet"]
fn deploy_approve_refused() {
    let repo = approve_in_prod();
    repo.login("ann");
    assert_eq!(repo.urepo(&["deploy", "c@prod"]).status, 0);
    expect(&repo, "deploy-approve-refused", 1);
}

#[test]
#[ignore = "D2: --force is not built yet"]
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
#[ignore = "D2: a rollback is not built yet"]
fn deploy_rollback() {
    let repo = c_in_qa();
    request_and_play(&repo, "c@prod");
    expect(&repo, "deploy-rollback", 0);
}

#[test]
#[ignore = "D2: a failed run is not shown yet"]
fn deploy_run_failed() {
    let repo = after_change_to_c();
    let run = repo.urepo(&["deploy", "c@qa"]);
    assert_eq!(run.status, 0, "{}", run.both());
    repo.fail("c");
    expect_with(&repo, "deploy-run-failed", 1, &support::DEPLOY_JOB);
}

#[test]
#[ignore = "D2: urepo deploy --json is not built yet"]
fn deploy_json() {
    expect_json(&live(), "deploy-json");
}

#[test]
#[ignore = "D2: urepo deploy --json is not built yet"]
fn deploy_request_json() {
    expect_json(&after_change_to_c(), "deploy-request-json");
}
