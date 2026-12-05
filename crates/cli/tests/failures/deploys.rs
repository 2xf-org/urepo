//! The failure cases of deploys. They belong to track D.

use super::*;

/// `run` fails halfway: urepo shows `failed`, claims nothing about what the
/// environment runs, and deploys again on the next request.
#[test]
fn a_run_that_fails_halfway_shows_failed_and_tries_again() {
    let repo = c_in_dev();
    passes(&repo.urepo(&["deploy", "c@qa"]));
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    repo.fail("c");
    let failed = repo.deploy_job(&["deploy", "c@qa", "--commit", &commit]);
    assert_eq!(failed.status, 1, "{}", failed.both());
    let deployments = repo.github.deployments("c", "qa");
    assert_eq!(
        deployments.last().map(|(_, state)| state.as_str()),
        Some("failure")
    );
    let status = repo.urepo(&["deploy"]);
    let line = row(&status.out, "c");
    assert!(line.contains("8d2c7f0   failed"), "{line}");
    repo.heal("c");
    passes(&repo.urepo(&["deploy", "c@qa"]));
    passes(&repo.deploy_job(&["deploy", "c@qa", "--commit", &commit]));
    let status = repo.urepo(&["deploy"]);
    assert!(!row(&status.out, "c").contains("failed"), "{}", status.out);
}

/// `verify` fails: the same, and the next environment stays closed for
/// that commit.
#[test]
fn a_failed_verify_closes_the_next_environment() {
    let mut repo = started();
    repo.replace(
        "urepo.toml",
        "[project.c]\ndeploy = \"wrangler\"\n",
        "[project.c.deploy]\nuse    = \"wrangler\"\nverify = \"sh-task smoke {environment}\"\n",
    );
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    passes(&repo.deploy_job(&["deploy", "all@dev"]));
    passes(&repo.urepo(&["deploy", "c@qa"]));
    repo.fail("acme");
    let failed = repo.deploy_job(&["deploy", "c@qa", "--commit", &sha]);
    assert_eq!(failed.status, 1, "{}", failed.both());
    repo.heal("acme");
    assert!(row(&repo.urepo(&["deploy"]).out, "c").contains("failed"));
    let refused = repo.urepo(&["deploy", "c@prod", "--commit", &sha]);
    assert_eq!(refused.status, 1, "{}", refused.both());
    assert!(refused.err.contains("verify failed"), "{}", refused.err);
}

/// A request comes from a branch: urepo refuses it, with the reason.
#[test]
fn a_request_from_a_branch_is_refused() {
    let repo = c_in_dev();
    let sha = repo.head();
    let run = repo.urepo_with(
        &["deploy", "c@qa", "--commit", &sha],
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
    assert_eq!(run.status, 1, "{}", run.both());
    assert!(run.err.contains("only main deploys"), "{}", run.err);
    assert_eq!(repo.github.deployments("c", "qa").len(), 1);
    assert!(
        repo.github.dispatches().is_empty(),
        "a branch requests nothing"
    );
}

/// An approval comes from a person who is not named: urepo refuses it,
/// with the reason.
#[test]
fn an_approval_from_a_person_who_is_not_named_is_refused() {
    let mut repo = c_in_dev();
    repo.append("urepo.toml", "\n[environment.qa]\napprove = [\"mara\"]\n");
    repo.commit("approve");
    repo.login("ann");
    passes(&repo.urepo(&["deploy", "c@qa"]));
    let refused = repo.urepo(&["deploy", "c@qa", "--approve"]);
    assert_eq!(refused.status, 1, "{}", refused.both());
    assert!(refused.err.contains("mara"), "{}", refused.err);
    assert!(
        repo.github
            .deployments("c", "qa")
            .iter()
            .all(|(_, state)| state != "in_progress"),
        "nothing runs"
    );
}

/// `all@qa`, and one project fails: urepo deploys the others, except the
/// projects that need the failed one.
#[test]
fn all_at_qa_deploys_the_others_when_one_fails() {
    let mut repo = with_two_more_sites();
    repo.append("c/index.html", "<p>new</p>\n");
    repo.append("f/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &["a", "b", "c", "d", "e", "f"]);
    passes(&repo.deploy_job(&["deploy", "all@dev"]));
    repo.fail("c");
    let run = repo.deploy_job(&["deploy", "all@qa"]);
    assert_eq!(run.status, 1, "{}", run.both());
    let last = |project: &str| repo.github.deployments(project, "qa").last().cloned();
    assert_eq!(
        last("c").map(|(_, state)| state),
        Some("failure".to_owned())
    );
    assert_ne!(
        last("e").map(|(commit, _)| commit),
        Some(sha.clone()),
        "e needs c, and waits"
    );
    assert_eq!(
        last("f"),
        Some((sha.clone(), "success".to_owned())),
        "f goes on"
    );
}

/// A deploy never takes a build of a different commit than the one whose
/// checks passed.
#[test]
fn a_deploy_never_takes_the_build_of_another_commit() {
    let mut repo = started();
    repo.append("c/index.html", "<p>x</p>\n");
    let checked = repo.commit("3e1f0c2");
    repo.github.mark(&checked, &PROJECTS);
    repo.append("c/index.html", "<p>y</p>\n");
    repo.commit("5f1a9b3");
    let run = repo.deploy_job(&["deploy", "c@dev", "--commit", &checked]);
    assert_eq!(
        run.status,
        1,
        "dev takes the newest commit of main: {}",
        run.both()
    );
    assert!(
        run.err.contains("c@dev cannot take") && run.err.contains("fix: urepo deploy c@dev"),
        "{}",
        run.err
    );
    let sent = repo.calls_of("wrangler sends");
    assert!(sent.is_empty(), "a refused deploy sends nothing: {sent:?}");
    let run = repo.deploy_job(&["deploy", "all@dev"]);
    assert_eq!(
        run.status,
        0,
        "the newest commit of main has no check yet, so dev waits: {}",
        run.both()
    );
    assert!(
        run.err.contains("c@dev waits, because the check of"),
        "{}",
        run.err
    );
    assert!(
        !repo
            .calls_of("wrangler sends")
            .iter()
            .any(|call| call.contains("<p>y</p>")),
        "{:?}",
        repo.calls()
    );
}

/// A deploy that a run of the deploy workflow wrote in a form that urepo
/// cannot read is refused, and the fix names the run.
#[test]
fn a_malformed_record_in_the_forge_is_refused() {
    let repo = started();
    let sha = repo.head();
    repo.github.deployment(
        "c",
        "qa",
        &sha,
        json!({"build": 5, "keep": "c/dist"}),
        &["success"],
    );
    let run = repo.urepo(&["deploy"]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert!(
        run.err.contains("the deploy workflow wrote cannot be read")
            && run.err.contains("  fix: delete the artifact ")
            && run
                .err
                .ends_with(", and deploy to that environment again\n"),
        "{}",
        run.err
    );
}

/// A GitHub deployment that no deploy job of `main` wrote, from anyone
/// with write access, counts for no rule: not as a deploy that succeeded,
/// and not as the build that the next environment takes.
#[test]
fn a_deployment_that_no_deploy_job_of_main_wrote_counts_for_nothing() {
    let mut repo = started();
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    for run in [None, Some("17")] {
        let mut payload = json!({"build": "0b5e", "keep": ["c/dist"]});
        if let Some(run) = run {
            payload["run_id"] = json!(run);
        } else {
            payload["run_id"] = json!(null);
        }
        repo.github
            .deployment("c", "dev", &sha, payload, &["success"]);
    }
    let status = repo.urepo(&["deploy"]);
    assert!(
        row(&status.out, "c").starts_with("c         8d2c7f0"),
        "{}",
        status.out
    );
    let refused = repo.urepo(&["deploy", "c@qa", "--commit", &sha]);
    assert_eq!(refused.status, 1, "{}", refused.both());
    assert!(repo.github.dispatches().is_empty(), "nothing is requested");
}

/// An `auto` environment uses only its own secrets: the job of `dev` deploys
/// to `dev` only and asks for no other run, and the job of `qa`, which runs
/// after it in the same run with the secrets of `qa`, deploys what `dev`
/// made live.
#[test]
fn an_auto_environment_uses_only_its_own_secrets() {
    let mut repo = Repo::acme();
    repo.append("urepo.toml", "\n[environment.qa]\nauto = true\n");
    let sha = repo.commit("auto");
    repo.relabel(&sha, "8d2c7f0");
    passes(&repo.urepo(&["run"]));
    repo.github.mark(&sha, &PROJECTS);
    for project in ["a", "b", "c"] {
        for environment in ENVIRONMENTS {
            repo.github.deployed(project, environment, &sha);
        }
    }
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    let mut variables = DEPLOY_JOB.to_vec();
    variables.push(("CLOUDFLARE_API_TOKEN", "the-token-of-dev"));
    passes(&repo.urepo_with(&["deploy", "all@dev"], &variables));
    let deploys = repo.calls_of("wrangler deploy");
    assert!(
        !deploys.is_empty()
            && deploys
                .iter()
                .all(|call| call.starts_with("wrangler deploy --env dev ")),
        "{deploys:?}"
    );
    assert!(repo.github.requests().is_empty());
    let mut variables = DEPLOY_JOB.to_vec();
    variables.push(("CLOUDFLARE_API_TOKEN", "the-token-of-qa"));
    passes(&repo.urepo_with(&["deploy", "c@qa", "--commit", &sha], &variables));
    let deploys = repo.calls_of("wrangler deploy");
    assert!(
        deploys
            .last()
            .is_some_and(|call| call.starts_with("wrangler deploy --env qa ")),
        "{deploys:?}"
    );
    assert!(repo.github.requests().is_empty());
}

/// The script of step `position` of the job `job` of the deploy workflow,
/// as GitHub reads it, with the variables of the step.
fn deploy_step(job: &str, position: usize) -> (String, Vec<(String, String)>) {
    use saphyr::{LoadableYamlNode, Scalar, Yaml};
    let text = include_str!("../../../ext/forge-github/tests/golden/deploy.yml");
    let documents = Yaml::load_from_str(text).expect("the workflow is YAML");
    let get = |node: &Yaml<'static>, key: &str| node.as_mapping_get(key).cloned();
    let string = |node: Option<Yaml<'_>>| match node {
        Some(Yaml::Value(Scalar::String(value)) | Yaml::Representation(value, _, _)) => {
            value.to_string()
        }
        other => panic!("{other:?} is not a string"),
    };
    let jobs = get(&documents[0], "jobs").expect("the workflow has jobs");
    let found = get(&jobs, job).expect("the workflow has the job");
    let steps = get(&found, "steps").expect("the job has steps");
    let step = steps
        .as_sequence_get(position)
        .expect("the job has the step")
        .clone();
    let script = string(get(&step, "run"));
    let env = get(&step, "env").expect("the step has variables");
    let variables = env
        .as_mapping()
        .expect("the variables are a table")
        .iter()
        .map(|(name, value)| (string(Some(name.clone())), string(Some(value.clone()))))
        .collect();
    (script, variables)
}

/// The projects that the job `deploy-qa` of the deploy workflow puts back
/// the results of, for a run with `requested`, `project`, and `before`.
fn projects_of_the_job(requested: &str, project: &str, before: &str) -> String {
    let (script, variables) = deploy_step("deploy-qa", 2);
    let folder = tempfile::tempdir().expect("a temporary folder opens");
    let output = folder.path().join("output");
    let mut command = Command::new("bash");
    command
        .args(["--noprofile", "--norc", "-eo", "pipefail", "-c", &script])
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("GITHUB_OUTPUT", &output);
    for (name, value) in variables {
        let given = match name.as_str() {
            "REQUESTED" => requested,
            "PROJECT" => project,
            "BEFORE" => before,
            _ => panic!("{name} reads {value}, which the test does not know"),
        };
        command.env(name, given);
    }
    assert!(command.status().expect("bash runs").success());
    fs::read_to_string(output).expect("the step writes its output")
}

/// A deploy job puts back the results of only the projects that it
/// deploys: the requested one, or those that the job before deployed.
#[test]
fn a_deploy_job_lists_only_the_projects_that_it_deploys() {
    assert_eq!(projects_of_the_job("true", "c", "[]"), "list= c \n");
    let before =
        r#"[{"project": "a", "commit": "7b9d4a5"}, {"project": "b", "commit": "7b9d4a5"}]"#;
    assert_eq!(projects_of_the_job("false", "all", before), "list= a b \n");
    assert_eq!(projects_of_the_job("false", "all", "[]"), "list=  \n");
}

/// A deploy job reaches its time limit while a deploy runs: the job
/// `finish` of its run writes that deploy as `failed`, leaves the deploys of
/// other runs alone, and the next deploy goes at once.
#[test]
fn the_job_finish_ends_a_deploy_that_its_job_left_running_as_failed() {
    let repo = c_in_dev();
    passes(&repo.urepo(&["deploy", "c@qa"]));
    let commit = repo
        .github
        .requested_commit()
        .expect("a request names its commit");
    let build = json!({"build": "0b5e", "keep": ["c/dist"], "run_id": "9077"});
    repo.github
        .deployment("c", "qa", &commit, build, &["in_progress"]);
    let other = json!({"build": "0b5e", "keep": ["a/dist"], "run_id": "9078"});
    repo.github
        .deployment("a", "qa", &commit, other, &["in_progress"]);
    let (script, variables) = deploy_step("finish", 0);
    let mut command = Command::new("bash");
    command
        .args(["--noprofile", "--norc", "-eo", "pipefail", "-c", &script])
        .env_clear()
        .env("PATH", std::env::var("PATH").unwrap_or_default())
        .env("GITHUB_API_URL", repo.github.address())
        .env("GITHUB_REPOSITORY", "acme/acme");
    for (name, value) in variables {
        let given = match value.as_str() {
            "${{ github.token }}" => "acme-token".to_owned(),
            "${{ github.run_id }}" => "9077".to_owned(),
            "${{ runner.temp }}/urepo-deploys" => {
                repo.github.deploys_folder().display().to_string()
            }
            _ => panic!("{name} reads {value}, which the test does not know"),
        };
        command.env(name, given);
    }
    let finished = command.output().expect("bash runs");
    assert!(
        finished.status.success(),
        "{}",
        String::from_utf8_lossy(&finished.stderr)
    );
    repo.github.end_run("9077");
    let last = |project: &str| {
        repo.github
            .deployments(project, "qa")
            .last()
            .map(|(_, state)| state.clone())
    };
    assert_eq!(last("c").as_deref(), Some("failure"));
    assert_eq!(
        last("a").as_deref(),
        Some("in_progress"),
        "a deploy of another run stays"
    );
    let status = repo.urepo(&["deploy"]);
    assert!(row(&status.out, "c").contains("failed"), "{}", status.out);
    let mut variables = DEPLOY_JOB.to_vec();
    variables.push(("GITHUB_RUN_ID", "9079"));
    passes(&repo.urepo_with(&["deploy", "c@qa", "--commit", &commit], &variables));
    assert_eq!(last("c").as_deref(), Some("success"));
    assert_eq!(
        repo.github
            .payloads("c", "qa")
            .last()
            .map(|payload| payload["run_id"].clone()),
        Some(json!("9079")),
        "a deploy names the run of its job"
    );
}

/// Each deploy job of the workflow that `urepo init` writes passes on the
/// secrets that the deploy extensions name, one by one, and no other.
#[test]
fn the_deploy_workflow_passes_on_only_the_secrets_that_a_deploy_names() {
    let repo = Repo::acme();
    passes(&repo.urepo(&["init"]));
    let text = repo.read(".github/workflows/deploy.yml");
    for name in ["CLOUDFLARE_API_TOKEN", "CLOUDFLARE_ACCOUNT_ID"] {
        assert_eq!(
            text.matches(&format!("          {name}: ${{{{ secrets.{name} }}}}\n"))
                .count(),
            3,
            "{name} in the job of each environment"
        );
    }
    assert!(!text.contains("toJSON(secrets)"), "{text}");
}

/// The deploy job keeps the files of a build in the bucket of `[cache]`,
/// so another machine can deploy it. A bucket that does not answer fails
/// the deploy with the fix, and the environment keeps what it runs.
#[test]
fn a_deploy_whose_bucket_does_not_answer_fails_with_the_fix() {
    let mut repo = started();
    repo.append(
        "urepo.toml",
        "\n[cache]\nbucket   = \"s3://acme-cache\"\nendpoint = \"http://127.0.0.1:9\"\n",
    );
    repo.append("c/index.html", "<p>new</p>\n");
    let sha = repo.commit("3e1f0c2");
    repo.github.mark(&sha, &PROJECTS);
    let run = repo.deploy_job(&["deploy", "c@dev", "--commit", &sha]);
    assert_eq!(run.status, 1, "{}", run.both());
    assert!(
        run.err.contains("did not keep the build of c")
            && run
                .err
                .contains("fix: check bucket and endpoint in [cache]"),
        "{}",
        run.both()
    );
    assert!(
        repo.calls_of("wrangler deploy").is_empty(),
        "{:?}",
        repo.calls()
    );
}

/// GitHub answers the deployments with 502: each cell that urepo cannot
/// read is `unknown`, and `urepo deploy` exits with 1, never with a cell
/// that claims what runs.
#[test]
fn a_forge_that_fails_makes_the_cells_unknown_and_exits_with_one() {
    let repo = c_in_dev();
    repo.github.fail_next("/deployments", 502, 1000);
    let status = repo.urepo(&["deploy"]);
    assert_eq!(status.status, 1, "{}", status.both());
    assert!(row(&status.out, "c").contains("unknown"), "{}", status.out);
    let request = repo.urepo(&["deploy", "c@qa"]);
    assert_ne!(request.status, 0, "{}", request.both());
    assert!(repo.github.dispatches().is_empty(), "nothing is requested");
}

/// GitHub answers slowly: urepo waits, and the answer counts.
#[test]
fn a_slow_forge_is_waited_for() {
    let repo = c_in_dev();
    repo.github.slow("/deployments", Duration::from_secs(1));
    let status = repo.urepo(&["deploy"]);
    passes(&status);
    assert!(row(&status.out, "c").contains("8d2c7f0"), "{}", status.out);
}

/// The artifacts that hold what each environment runs expired: urepo
/// cannot trust a deploy, so it promotes nothing.
#[test]
fn an_expired_record_promotes_nothing() {
    let repo = c_in_dev();
    repo.github.expire_artifacts();
    let request = repo.urepo(&["deploy", "c@qa", "--dry-run"]);
    assert_ne!(request.status, 0, "{}", request.both());
    assert!(!request.out.contains("can go"), "{}", request.out);
}
