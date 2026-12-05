//! The tests of the deploy workflow, the record, requests, and the facts of a job.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};
use urepo_api::{
    Build, Config, DeployConfig, DeployRecord, DeployState, Environment, ForgeChecks, ForgeDeploys,
    Job, Person, Project, Request, Workspace,
};
use urepo_sys::sim::{Behaviour, World};

use crate::GitHub;
use crate::tests::{acme, checks, commit, json_answer, parsed, world};

/// The call that lists page `page` of the deployments of `c` to `qa`.
fn deployments_call(page: usize) -> String {
    format!(
        "GET /repos/acme/acme/deployments?task=urepo%3Ac&environment=qa&per_page=100&page={page}"
    )
}

/// A deployment of `c` at `sha` that names the run `run`, or no run.
fn deployment(id: u64, sha: &str, run: Option<&str>) -> Value {
    json!({"id": id, "sha": sha, "payload": {"build": "forged", "keep": ["c/dist"], "run_id": run}})
}

/// A deploy of `c` to `qa` as a deploy job writes it.
fn written(id: &str, sha: &str, digest: &str, state: &str) -> Value {
    json!({
        "id": id,
        "environment": "qa",
        "build": {"project": "c", "commit": sha, "digest": digest, "keep": ["c/dist"], "image": null},
        "state": state,
        "by": null,
        "force": null,
    })
}

/// The zip archive of an artifact that holds `deploys`.
fn archive(deploys: &[Value]) -> Vec<u8> {
    use std::io::Write as _;
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for deploy in deploys {
        zip.start_file(
            format!("{}.json", deploy["id"].as_str().unwrap()),
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        zip.write_all(&serde_json::to_vec(deploy).unwrap()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

/// The answers of GitHub for the run `id` of `path` on `branch` for
/// `event`, with `status` and the artifacts `(name, expired, deploys)`.
fn run_answers(
    id: &str,
    run: (&str, &str, &str, &str),
    artifacts: &[(&str, bool, Vec<Value>)],
) -> Vec<(String, (u16, Vec<u8>))> {
    let (path, branch, event, status) = run;
    let mut answers = vec![
        json_answer(
            &format!("GET /repos/acme/acme/actions/runs/{id}"),
            &json!({"id": 1, "path": path, "head_branch": branch, "event": event, "status": status}),
        ),
        json_answer(
            &format!("GET /repos/acme/acme/actions/runs/{id}/artifacts?per_page=100"),
            &json!({"artifacts": artifacts.iter().map(|(name, expired, _)| json!({
                "name": name,
                "expired": expired,
                "archive_download_url": format!("https://api.github.com/download/{id}/{name}"),
            })).collect::<Vec<_>>()}),
        ),
    ];
    for (name, _, deploys) in artifacts {
        answers.push((
            format!("GET /download/{id}/{name}"),
            (200, archive(deploys)),
        ));
    }
    answers
}

const DEPLOY_RUN: (&str, &str, &str, &str) = (
    ".github/workflows/deploy.yml",
    "main",
    "repository_dispatch",
    "completed",
);

/// The deploys of `c` to `qa` that GitHub with `answers` gives.
fn record_of(answers: Vec<(String, (u16, Vec<u8>))>) -> Result<Vec<DeployRecord>, String> {
    let (mut world, _) = world(answers.into_iter().collect());
    let forge = GitHub::new(Path::new("/work/acme"));
    world
        .run(async |sys| forge.record(sys, "c", "qa").await)
        .finished()
        .unwrap()
        .map_err(|error| error.to_string())
}

const OLD: &str = "8d2c7f0aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const NEW: &str = "3e1f0c2aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

#[test]
fn the_record_is_what_the_deploy_runs_of_main_wrote_and_not_the_deployments() {
    let mut answers = vec![json_answer(
        &deployments_call(1),
        &json!([
            deployment(4, NEW, Some("501")),
            deployment(3, NEW, Some("500")),
            deployment(2, OLD, Some("500")),
            deployment(1, OLD, None),
        ]),
    )];
    answers.extend(run_answers(
        "501",
        (
            ".github/workflows/deploy.yml",
            "feature",
            "workflow_dispatch",
            "completed",
        ),
        &[],
    ));
    answers.extend(run_answers(
        "500",
        DEPLOY_RUN,
        &[(
            "urepo-deploys-qa-1",
            false,
            vec![written("3", NEW, "b2", "succeeded")],
        )],
    ));
    let deploys = record_of(answers).unwrap();
    let found: Vec<(&str, &str, &str, DeployState)> = deploys
        .iter()
        .map(|deploy| {
            (
                deploy.id.as_str(),
                deploy.build.commit.as_str(),
                deploy.build.digest.as_str(),
                deploy.state,
            )
        })
        .collect();
    assert_eq!(
        found,
        [("3", NEW, "b2", DeployState::Succeeded)],
        "4 is of a run of a branch, 2 is not in the artifact, and 1 names no run"
    );
}

#[test]
fn a_run_of_another_workflow_branch_or_event_counts_for_nothing() {
    for run in [
        (".github/workflows/check.yml", "main", "push", "completed"),
        (
            ".github/workflows/deploy.yml",
            "feature",
            "repository_dispatch",
            "completed",
        ),
        (".github/workflows/deploy.yml", "main", "push", "completed"),
        (
            ".github/workflows/deploy.yml",
            "main",
            "pull_request",
            "completed",
        ),
    ] {
        let mut answers = vec![json_answer(
            &deployments_call(1),
            &json!([deployment(3, NEW, Some("500"))]),
        )];
        answers.extend(run_answers(
            "500",
            run,
            &[(
                "urepo-deploys-qa-1",
                false,
                vec![written("3", NEW, "b2", "succeeded")],
            )],
        ));
        assert_eq!(record_of(answers).unwrap(), [], "{run:?}");
    }
}

#[test]
fn a_deploy_that_its_job_left_running_failed_and_what_its_job_wrote_wins_over_finish() {
    for (job, finish, expected) in [
        ("running", None, DeployState::Failed),
        ("running", Some("failed"), DeployState::Failed),
        ("succeeded", Some("failed"), DeployState::Succeeded),
    ] {
        let mut answers = vec![json_answer(
            &deployments_call(1),
            &json!([deployment(3, NEW, Some("500"))]),
        )];
        let mut artifacts = vec![(
            "urepo-deploys-qa-1",
            false,
            vec![written("3", NEW, "b2", job)],
        )];
        if let Some(finish) = finish {
            artifacts.push((
                "urepo-deploys-finish-1",
                false,
                vec![written("3", NEW, "b2", finish)],
            ));
        }
        answers.extend(run_answers("500", DEPLOY_RUN, &artifacts));
        let deploys = record_of(answers).unwrap();
        assert_eq!(deploys.len(), 1);
        assert_eq!(deploys[0].state, expected, "{job} {finish:?}");
    }
}

#[test]
fn when_the_deploys_of_a_run_expired_urepo_knows_nothing_older() {
    let mut answers = vec![json_answer(
        &deployments_call(1),
        &json!([
            deployment(3, NEW, Some("600")),
            deployment(2, OLD, Some("500"))
        ]),
    )];
    answers.extend(run_answers(
        "600",
        DEPLOY_RUN,
        &[("urepo-deploys-qa-1", true, Vec::new())],
    ));
    answers.extend(run_answers(
        "500",
        DEPLOY_RUN,
        &[(
            "urepo-deploys-qa-1",
            false,
            vec![written("2", OLD, "b1", "succeeded")],
        )],
    ));
    assert_eq!(record_of(answers).unwrap(), []);
}

#[test]
fn a_run_that_goes_on_blocks_nothing_with_what_it_did_not_write() {
    let mut answers = vec![json_answer(
        &deployments_call(1),
        &json!([deployment(3, NEW, Some("500"))]),
    )];
    let running = (
        ".github/workflows/deploy.yml",
        "main",
        "repository_dispatch",
        "in_progress",
    );
    answers.extend(run_answers("500", running, &[]));
    assert_eq!(record_of(answers).unwrap(), []);
}

#[test]
fn every_page_of_deployments_is_read_and_the_newest_id_comes_first() {
    let mut first: Vec<Value> = (3..103).map(|id| deployment(id, NEW, None)).collect();
    first.insert(0, deployment(2, OLD, Some("500")));
    first.truncate(100);
    let mut answers = vec![
        json_answer(&deployments_call(1), &json!(first)),
        json_answer(
            &deployments_call(2),
            &json!([deployment(500, NEW, Some("500"))]),
        ),
    ];
    answers.extend(run_answers(
        "500",
        DEPLOY_RUN,
        &[(
            "urepo-deploys-qa-1",
            false,
            vec![
                written("2", OLD, "b1", "succeeded"),
                written("500", NEW, "b2", "succeeded"),
            ],
        )],
    ));
    let ids: Vec<String> = record_of(answers)
        .unwrap()
        .into_iter()
        .map(|deploy| deploy.id)
        .collect();
    assert_eq!(ids, ["500", "2"]);
}

#[test]
fn a_deploy_that_cannot_be_read_names_its_run_and_the_fix() {
    let mut answers = vec![json_answer(
        &deployments_call(1),
        &json!([deployment(3, NEW, Some("500"))]),
    )];
    answers.extend(run_answers(
        "500",
        DEPLOY_RUN,
        &[(
            "urepo-deploys-qa-1",
            false,
            vec![json!({"id": "3", "build": 5})],
        )],
    ));
    let error = record_of(answers).unwrap_err();
    assert!(
        error.starts_with("the deploys that run 500 of the deploy workflow wrote cannot be read"),
        "{error}"
    );
    assert!(
        error.ends_with(
            "\n  fix: delete the artifact urepo-deploys-qa-1 of run 500 on GitHub, and deploy to that environment again"
        ),
        "{error}"
    );
}

/// The variables of a deploy job of the run `9`, which writes its deploys
/// in `/job/deploys`.
const IN_A_DEPLOY_JOB: [(&str, &str); 6] = [
    ("GITHUB_ACTIONS", "true"),
    ("GITHUB_REF", "refs/heads/main"),
    (
        "GITHUB_WORKFLOW_REF",
        "acme/acme/.github/workflows/deploy.yml@refs/heads/main",
    ),
    ("GITHUB_EVENT_NAME", "repository_dispatch"),
    ("GITHUB_RUN_ID", "9"),
    ("UREPO_DEPLOYS", "/job/deploys"),
];

#[test]
fn a_deploy_job_writes_each_deploy_that_it_makes_and_reads_it_back_before_the_upload() {
    let mut answers: BTreeMap<String, (u16, Vec<u8>)> = BTreeMap::from([
        json_answer("POST /repos/acme/acme/deployments", &json!({"id": 42})),
        json_answer(
            "POST /repos/acme/acme/deployments/42/statuses",
            &json!({"id": 1}),
        ),
        json_answer(
            &deployments_call(1),
            &json!([{"id": 42, "sha": NEW, "payload": {"build": "b2", "run_id": "9"}}]),
        ),
    ]);
    answers.extend(run_answers(
        "9",
        (
            ".github/workflows/deploy.yml",
            "main",
            "repository_dispatch",
            "in_progress",
        ),
        &[],
    ));
    let (mut world, seen) = world(answers);
    for (name, value) in IN_A_DEPLOY_JOB {
        world.set_variable(name, value);
    }
    let forge = GitHub::new(Path::new("/work/acme"));
    let build = Build {
        project: "c".to_owned(),
        commit: NEW.parse().unwrap(),
        digest: "b2".to_owned(),
        keep: vec!["c/dist".to_owned()],
        image: None,
    };
    let (running, done, file) = world
        .run(async |sys| {
            let deployment = DeployRecord {
                id: String::new(),
                environment: "qa".to_owned(),
                build: build.clone(),
                state: DeployState::Running,
                by: None,
                force: None,
            };
            let id = forge.add_record(sys, &deployment).await.unwrap();
            assert_eq!(id, "42");
            let running = forge.record(sys, "c", "qa").await.unwrap();
            forge
                .set_state(sys, &id, DeployState::Succeeded)
                .await
                .unwrap();
            let done = forge.record(sys, "c", "qa").await.unwrap();
            let file = sys.read(Path::new("/job/deploys/42.json")).unwrap();
            (running, done, file)
        })
        .finished()
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].call, "POST /repos/acme/acme/deployments");
    assert_eq!(seen[0].body["ref"], NEW);
    assert_eq!(seen[0].body["task"], "urepo:c");
    assert_eq!(seen[0].body["payload"]["run_id"], "9");
    assert_eq!(seen[0].body["required_contexts"], json!([]));
    assert_eq!(running[0].state, DeployState::Running);
    assert_eq!(done[0].state, DeployState::Succeeded);
    assert_eq!(done[0].build, build);
    let file: DeployRecord = serde_json::from_slice(&file).unwrap();
    assert_eq!(file, done[0]);
}

#[test]
fn a_deploy_job_that_cannot_keep_its_deploys_refuses_to_deploy() {
    let (mut world, seen) = world(BTreeMap::new());
    for (name, value) in &IN_A_DEPLOY_JOB[..5] {
        world.set_variable(*name, *value);
    }
    let forge = GitHub::new(Path::new("/work/acme"));
    let deployment = DeployRecord {
        id: String::new(),
        environment: "qa".to_owned(),
        build: Build {
            project: "c".to_owned(),
            commit: commit(),
            digest: "b2".to_owned(),
            keep: Vec::new(),
            image: Some("ghcr.io/acme/acme/c@sha256:b2".to_owned()),
        },
        state: DeployState::Running,
        by: None,
        force: None,
    };
    let error = world
        .run(async |sys| forge.add_record(sys, &deployment).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert!(
        error.to_string().contains("UREPO_DEPLOYS is not set"),
        "{error}"
    );
    assert!(seen.lock().unwrap().is_empty(), "no deployment is made");
}

#[test]
fn a_request_is_a_dispatch_to_the_deploy_workflow() {
    let answers = BTreeMap::from([(
        "POST /repos/acme/acme/dispatches".to_owned(),
        (204, Vec::new()),
    )]);
    let (mut world, seen) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let request = Request {
        project: "c".to_owned(),
        environment: "qa".to_owned(),
        commit: commit(),
        approve: true,
        force: Some("hotfix".to_owned()),
        by: Some("mara".to_owned()),
    };
    world
        .run(async |sys| forge.request(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        seen.lock().unwrap()[0].body,
        json!({"event_type": "urepo-deploy", "client_payload": {
            "project": "c",
            "environment": "qa",
            "commit": commit().as_str(),
            "approve": true,
            "force": "hotfix",
            "by": "mara",
        }})
    );
}

#[test]
fn only_a_deploy_event_on_main_deploys_here_and_a_job_knows_its_branch() {
    let forge = GitHub::new(Path::new("/work/acme"));
    let job = |variables: &[(&str, &str)]| {
        let mut world = World::new(5);
        for (name, value) in variables {
            world.set_variable(*name, *value);
        }
        world.run(async |sys| forge.job(sys)).finished().unwrap()
    };
    let ci = |branch: &str, deploys: bool| Job::Ci {
        branch: branch.to_owned(),
        deploys,
    };
    let deploy_job = [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_REF", "refs/heads/main"),
        (
            "GITHUB_WORKFLOW_REF",
            "acme/acme/.github/workflows/deploy.yml@refs/heads/main",
        ),
        ("GITHUB_EVENT_NAME", "workflow_run"),
    ];
    assert_eq!(job(&deploy_job), ci("main", true));
    assert_eq!(job(&deploy_job[..3]), ci("main", false));
    let mut branch = deploy_job;
    branch[1] = ("GITHUB_REF", "refs/heads/feature");
    assert_eq!(job(&branch), ci("feature", false));
    let mut file_of_a_branch = deploy_job;
    file_of_a_branch[2] = (
        "GITHUB_WORKFLOW_REF",
        "acme/acme/.github/workflows/deploy.yml@refs/heads/feature",
    );
    assert_eq!(job(&file_of_a_branch), ci("main", false));
    let mut check = deploy_job;
    check[3] = ("GITHUB_EVENT_NAME", "push");
    assert_eq!(job(&check), ci("main", false));
    let pull_request = [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_REF", "refs/pull/7/merge"),
        ("GITHUB_HEAD_REF", "main"),
        ("GITHUB_EVENT_NAME", "repository_dispatch"),
        (
            "GITHUB_WORKFLOW_REF",
            "acme/acme/.github/workflows/deploy.yml@refs/heads/main",
        ),
    ];
    assert_eq!(job(&pull_request), ci("main", false));
    assert_eq!(job(&[]), Job::Laptop);
}

/// Only a push to `main` writes the shared cache: a pull request whose
/// head branch is named `main`, another event, or another ref never does.
#[test]
fn only_a_push_to_main_writes_the_shared_cache() {
    let forge = GitHub::new(Path::new("/work/acme"));
    let events = [
        "push",
        "pull_request",
        "pull_request_target",
        "workflow_run",
        "",
    ];
    let references = [
        "refs/heads/main",
        "refs/pull/7/merge",
        "refs/heads/feature",
        "main",
        "",
    ];
    let heads = ["", "main"];
    for actions in ["true", ""] {
        for event in events {
            for reference in references {
                for head in heads {
                    let mut world = World::new(5);
                    for (name, value) in [
                        ("GITHUB_ACTIONS", actions),
                        ("GITHUB_EVENT_NAME", event),
                        ("GITHUB_REF", reference),
                        ("GITHUB_HEAD_REF", head),
                    ] {
                        world.set_variable(name, value);
                    }
                    let writes = world
                        .run(async |sys| forge.pushes_main(sys))
                        .finished()
                        .unwrap();
                    let expected =
                        actions == "true" && event == "push" && reference == "refs/heads/main";
                    assert_eq!(writes, expected, "{actions} {event} {reference} {head}");
                }
            }
        }
    }
}

#[test]
fn an_automatic_environment_deploys_in_the_same_run_and_asks_for_no_other_run() {
    let text = checks(&mut World::new(5), &acme()).remove(1).text;
    assert!(
        text.contains("    needs: [plan, deploy-dev]\n"),
        "qa is automatic"
    );
    assert!(text.contains("    needs: [plan]\n    if: ${{ !cancelled() && needs.plan.result == 'success' && needs.plan.outputs.environment == 'prod' }}"), "prod is not");
    assert!(!text.contains("dispatches"));
    assert!(!text.contains("contents: write"));
    assert_eq!(text.matches("contents: read").count(), 4);
}

#[test]
fn a_deploy_job_puts_back_the_check_results_of_each_deployed_project() {
    let project = |name: &str, deploy: Option<DeployConfig>| Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "js".to_owned(),
        workspace: Workspace::default(),
        locked: None,
        needs: Vec::new(),
        deploy,
        tasks: Vec::new(),
        services: None,
        tools: Vec::new(),
        failure: None,
    };
    let wrangler = DeployConfig {
        extension: Some("wrangler".to_owned()),
        ..DeployConfig::default()
    };
    let projects = [project("site", Some(wrangler)), project("design", None)];
    let forge = GitHub::new(Path::new("/work/acme"));
    let files = World::new(5)
        .run(async |sys| forge.checks(sys, &acme(), &projects))
        .finished()
        .unwrap()
        .unwrap();
    let text = &files[1].text;
    let workflow = parsed(text);
    for environment in ["dev", "qa", "prod"] {
        let steps = workflow["jobs"][format!("deploy-{environment}")]["steps"]
            .as_array()
            .unwrap()
            .clone();
        let restores: Vec<&Value> = steps
            .iter()
            .filter(|step| {
                step["uses"] == "actions/cache/restore@0057852bfaa89a56745cba8c7296529d2fc39830"
            })
            .collect();
        assert_eq!(restores.len(), 1, "only site is deployed");
        assert_eq!(
            restores[0]["if"], "contains(steps.projects.outputs.list, ' site ')",
            "{environment} puts back site only when it deploys site"
        );
        assert_eq!(
            restores[0]["with"]["key"],
            "urepo-${{ runner.os }}-site@${{ needs.plan.outputs.commit || github.sha }}"
        );
        assert_eq!(
            restores[0]["with"]["restore-keys"], "urepo-${{ runner.os }}-site@",
            "a name of a project holds no @, so it never starts the name of another"
        );
        let list = steps.iter().find(|step| step["id"] == "projects").unwrap();
        assert!(list["run"].as_str().unwrap().contains("list=\"site\""));
    }
    assert!(!text.contains("design"), "design is not deployed");
}

#[test]
fn an_environment_without_auto_deploys_only_on_a_request_for_it() {
    let mut config = acme();
    for environment in &mut config.environments {
        environment.auto = false;
    }
    let text = checks(&mut World::new(5), &config).remove(1).text;
    for environment in ["qa", "prod"] {
        assert!(
            text.contains(&format!("  deploy-{environment}:\n    needs: [plan]\n    if: ${{{{ !cancelled() && needs.plan.result == 'success' && needs.plan.outputs.environment == '{environment}' }}}}\n")),
            "{environment}"
        );
    }
    assert!(!text.contains("deploy-dev.outputs"));
}

#[test]
fn the_deploy_workflow_of_acme_is_its_golden_file() {
    let config = Config {
        urepo: "202701.1.0".to_owned(),
        environments: ["dev", "qa", "prod"]
            .iter()
            .map(|name| Environment {
                name: (*name).to_owned(),
                auto: *name == "dev" || *name == "qa",
                approve: Vec::new(),
            })
            .collect(),
        ..Config::default()
    };
    let files = checks(&mut World::new(5), &config);
    assert_eq!(files[1].path, ".github/workflows/deploy.yml");
    assert_eq!(files[1].text, include_str!("../../tests/golden/deploy.yml"));
}

#[test]
fn each_deploy_job_runs_in_its_environment_in_its_queue_with_only_the_named_secrets() {
    let mut config = acme();
    config.deploys.insert(
        "fly".to_owned(),
        urepo_api::DeployCommands {
            run: vec!["fly deploy".to_owned()],
            secrets: vec!["FLY_API_TOKEN".to_owned()],
            ..urepo_api::DeployCommands::default()
        },
    );
    let deployed = |name: &str, deploy: DeployConfig| Project {
        name: name.to_owned(),
        path: name.to_owned(),
        lang: "js".to_owned(),
        workspace: Workspace::default(),
        locked: None,
        needs: Vec::new(),
        deploy: Some(deploy),
        tasks: Vec::new(),
        services: None,
        tools: Vec::new(),
        failure: None,
    };
    let mut own = DeployConfig::default();
    own.commands.run = vec!["sh deploy.sh".to_owned()];
    own.commands.secrets = vec![
        "CLOUDFLARE_API_TOKEN".to_owned(),
        "FLY_API_TOKEN".to_owned(),
    ];
    let projects = [
        deployed("a", own),
        deployed(
            "b",
            DeployConfig {
                extension: Some("fly".to_owned()),
                ..DeployConfig::default()
            },
        ),
    ];
    let forge = GitHub::new(Path::new("/work/acme"));
    let text = World::new(5)
        .run(async |sys| forge.checks(sys, &config, &projects))
        .finished()
        .unwrap()
        .unwrap()
        .remove(1)
        .text;
    let workflow = parsed(&text);
    assert_eq!(workflow["permissions"], json!({"contents": "read"}));
    assert!(
        !workflow["on"]
            .as_object()
            .unwrap()
            .contains_key("pull_request_target")
    );
    let plan = workflow["jobs"]["plan"]["if"].as_str().unwrap();
    assert!(
        plan.starts_with("github.ref == 'refs/heads/main' && "),
        "only main deploys: {plan}"
    );
    for guard in [
        "github.event.workflow_run.conclusion == 'success'",
        "github.event.workflow_run.event == 'push'",
        "github.event.workflow_run.head_repository.full_name == github.repository",
    ] {
        assert!(plan.contains(guard), "{guard}: {plan}");
    }
    for environment in ["dev", "qa", "prod"] {
        let job = &workflow["jobs"][format!("deploy-{environment}")];
        assert_eq!(job["environment"], environment);
        assert_eq!(
            job["concurrency"],
            json!({
                "group": format!("deploy-{environment}"),
                "cancel-in-progress": false,
                "queue": "max",
            }),
            "the deploys to {environment} take their turns in one queue, and a request that waits is never cancelled"
        );
        let mut permissions =
            json!({"contents": "read", "actions": "read", "deployments": "write"});
        if environment == "dev" {
            permissions["packages"] = json!("write");
        }
        assert_eq!(
            job["permissions"], permissions,
            "only {environment} of the three makes builds, so only dev pushes images"
        );
        let steps = job["steps"].as_array().unwrap();
        let deploy = steps.iter().find(|step| step["id"] == "deploy").unwrap();
        let secrets: Vec<(&String, &Value)> = deploy["env"]
            .as_object()
            .unwrap()
            .iter()
            .filter(|(_, value)| value.as_str().unwrap_or_default().contains("secrets"))
            .collect();
        assert_eq!(
            secrets,
            [
                (
                    &"CLOUDFLARE_API_TOKEN".to_owned(),
                    &json!("${{ secrets.CLOUDFLARE_API_TOKEN }}")
                ),
                (
                    &"FLY_API_TOKEN".to_owned(),
                    &json!("${{ secrets.FLY_API_TOKEN }}")
                ),
            ],
            "{environment} passes on only the secrets that a deploy names"
        );
        let upload = steps
            .iter()
            .find(|step| {
                step["uses"] == "actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02"
            })
            .unwrap();
        assert_eq!(upload["if"], "always()");
        assert_eq!(
            upload["with"]["path"], deploy["env"]["UREPO_DEPLOYS"],
            "{environment} uploads the deploys that urepo wrote"
        );
        assert_eq!(
            upload["with"]["name"],
            format!("urepo-deploys-{environment}-${{{{ github.run_attempt }}}}")
        );
    }
    let words: Vec<&str> = text
        .split(|character: char| !(character.is_ascii_alphanumeric() || character == '_'))
        .collect();
    let reads = words.windows(2).filter(|pair| pair[0] == "secrets").count();
    assert_eq!(
        reads, 6,
        "secrets are read by name, two in each deploy step, and never whole"
    );
    assert!(!text.contains("toJSON(secrets)"));
}

#[test]
fn in_a_job_the_person_is_whoever_started_the_run_and_whoever_started_it_again() {
    let forge = GitHub::new(Path::new("/work/acme"));
    let person = |variables: &[(&str, &str)]| {
        let mut world = World::new(5);
        for (name, value) in variables {
            world.set_variable(*name, *value);
        }
        world
            .run(async |sys| forge.person(sys).await)
            .finished()
            .unwrap()
    };
    let started = |login: &str, again: Option<&str>| Person {
        login: login.to_owned(),
        again: again.map(str::to_owned),
    };
    let job = [("GITHUB_ACTIONS", "true"), ("GITHUB_ACTOR", "mara")];
    assert_eq!(person(&job).unwrap(), started("mara", None));
    let again = [job[0], job[1], ("GITHUB_TRIGGERING_ACTOR", "bob")];
    assert_eq!(person(&again).unwrap(), started("mara", Some("bob")));
    let same = [job[0], job[1], ("GITHUB_TRIGGERING_ACTOR", "mara")];
    assert_eq!(person(&same).unwrap(), started("mara", None));
    let error = person(&job[..1]).unwrap_err().to_string();
    assert!(error.contains("GITHUB_ACTOR is not set"), "{error}");
    assert!(error.contains("\n  fix: "), "{error}");
}

#[test]
fn on_a_laptop_the_person_is_the_login_of_gh_with_the_token_of_urepo() {
    let tokens: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
    let kept = Arc::clone(&tokens);
    let mut world = World::new(5);
    world.set_variable("GITHUB_TOKEN", "acme-token");
    world.process(move |invocation| {
        let command = invocation.command;
        if command.program != "gh" || command.arguments != ["api", "user"] {
            return None;
        }
        kept.lock()
            .unwrap()
            .push(command.variables.get("GH_TOKEN").cloned());
        Some(Behaviour::exit(0).stdout("{\"login\": \"mara\", \"id\": 7}\n"))
    });
    let forge = GitHub::new(Path::new("/work/acme"));
    let person = world
        .run(async |sys| forge.person(sys).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        person,
        Person {
            login: "mara".to_owned(),
            again: None
        }
    );
    assert_eq!(*tokens.lock().unwrap(), [Some("acme-token".to_owned())]);
}

#[test]
fn without_a_login_of_gh_urepo_does_not_know_the_person_and_names_the_fix() {
    let mut world = World::new(5);
    world.process(|invocation| {
        (invocation.command.program == "gh").then(|| Behaviour::exit(1).stderr("not logged in\n"))
    });
    let forge = GitHub::new(Path::new("/work/acme"));
    let error = world
        .run(async |sys| forge.person(sys).await)
        .finished()
        .unwrap()
        .unwrap_err();
    assert_eq!(
        error.to_string(),
        "urepo cannot tell who you are on GitHub, because gh api user did not answer\n  fix: gh auth login"
    );
}

#[test]
fn in_a_job_docker_logs_in_to_the_registry_with_the_token_of_the_job() {
    let forge = GitHub::new(Path::new("/work/acme"));
    let login = |variables: &[(&str, &str)]| {
        let mut world = World::new(5);
        for (name, value) in variables {
            world.set_variable(*name, *value);
        }
        world
            .run(async |sys| forge.registry_login(sys))
            .finished()
            .unwrap()
    };
    let job = [
        ("GITHUB_ACTIONS", "true"),
        ("GITHUB_TOKEN", "job-token"),
        ("GITHUB_ACTOR", "mara"),
    ];
    assert_eq!(
        login(&job),
        Some(urepo_api::RegistryLogin {
            host: "ghcr.io".to_owned(),
            user: "mara".to_owned(),
            password: "GITHUB_TOKEN".to_owned(),
        })
    );
    assert_eq!(login(&job[1..]), None, "a laptop uses the login of docker");
    assert_eq!(
        login(&[job[0]]),
        None,
        "a job without a token logs in to nothing"
    );
}

#[test]
fn the_registry_of_a_project_is_its_package_of_the_repository_in_lower_case() {
    let (mut world, _) = world(BTreeMap::new());
    world.set_variable("GITHUB_REPOSITORY", "Acme/Shop");
    let forge = GitHub::new(Path::new("/work/acme"));
    let registry = world
        .run(async |sys| forge.registry(sys, "Api").await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(registry, "ghcr.io/acme/shop/api");
}

/// The jobs of the deploy workflow of `acme`, as GitHub reads them.
fn deploy_jobs() -> Value {
    let text = checks(&mut World::new(5), &acme()).remove(1).text;
    parsed(&text)["jobs"].clone()
}

#[test]
fn a_deploy_job_has_a_time_limit_and_the_job_finish_ends_what_it_left_running() {
    let jobs = deploy_jobs();
    let deploys: Vec<String> = ["dev", "qa", "prod"]
        .iter()
        .map(|environment| format!("deploy-{environment}"))
        .collect();
    for name in &deploys {
        assert!(
            jobs[name]["timeout-minutes"].as_i64().is_some(),
            "{name} has a time limit"
        );
    }
    let finish = &jobs["finish"];
    assert_eq!(
        finish["needs"],
        json!(deploys),
        "finish waits for each deploy job"
    );
    let condition = finish["if"].as_str().unwrap();
    assert!(
        condition.starts_with("${{ always() && "),
        "finish runs when a job was cancelled: {condition}"
    );
    for result in ["failure", "cancelled"] {
        assert!(
            condition.contains(&format!("contains(needs.*.result, '{result}')")),
            "finish runs after a job that ended as {result}: {condition}"
        );
    }
    assert!(finish["timeout-minutes"].as_i64().unwrap() <= 5);
    assert_eq!(
        finish["permissions"],
        json!({"actions": "read", "deployments": "write"})
    );
    assert_eq!(finish["environment"], Value::Null, "finish gets no secret");
    let step = &finish["steps"][0];
    assert_eq!(step["env"]["RUN"], "${{ github.run_id }}");
    assert_eq!(step["env"]["GITHUB_TOKEN"], "${{ github.token }}");
    let upload = &finish["steps"][1];
    assert_eq!(
        upload["uses"],
        "actions/upload-artifact@ea165f8d65b6e75b540449e92b4886f43607fa02"
    );
    assert_eq!(upload["with"]["path"], step["env"]["FOLDER"]);
    assert_eq!(
        upload["with"]["name"], "urepo-deploys-finish-${{ github.run_attempt }}",
        "the deploys that finish writes are in the record that urepo trusts"
    );
}

#[test]
fn a_requested_deploy_job_passes_on_the_approval_and_the_reason_of_the_request() {
    let jobs = deploy_jobs();
    for environment in ["dev", "qa", "prod"] {
        let deploy = jobs[format!("deploy-{environment}")]["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|step| step["id"] == "deploy")
            .unwrap()
            .clone();
        let env = &deploy["env"];
        assert_eq!(
            env["APPROVE"],
            "${{ github.event.client_payload.approve == true && 'yes' || '' }}"
        );
        assert_eq!(env["FORCE"], "${{ github.event.client_payload.force }}");
        let script = deploy["run"].as_str().unwrap();
        let requested = script
            .lines()
            .find(|line| line.contains("\"$PROJECT@"))
            .unwrap();
        assert!(requested.contains("${APPROVE:+--approve}"), "{requested}");
        assert!(
            requested.contains("${FORCE:+--force \"$FORCE\"}"),
            "{requested}"
        );
        let automatic = script
            .lines()
            .find(|line| line.contains("\"$project@"))
            .unwrap();
        assert!(!automatic.contains("APPROVE"), "{automatic}");
        assert!(!automatic.contains("FORCE"), "{automatic}");
    }
}

#[test]
fn a_deploy_secret_with_the_name_of_a_secret_of_github_is_refused() {
    let mut config = acme();
    config.deploys.insert(
        "fly".to_owned(),
        urepo_api::DeployCommands {
            run: vec!["fly deploy".to_owned()],
            secrets: vec!["github_token".to_owned()],
            ..urepo_api::DeployCommands::default()
        },
    );
    let projects = [Project {
        name: "b".to_owned(),
        path: "b".to_owned(),
        lang: "js".to_owned(),
        workspace: Workspace::default(),
        locked: None,
        needs: Vec::new(),
        deploy: Some(DeployConfig {
            extension: Some("fly".to_owned()),
            ..DeployConfig::default()
        }),
        tasks: Vec::new(),
        services: None,
        tools: Vec::new(),
        failure: None,
    }];
    let forge = GitHub::new(Path::new("/work/acme"));
    let error = World::new(5)
        .run(async |sys| forge.checks(sys, &config, &projects))
        .finished()
        .unwrap()
        .unwrap_err()
        .to_string();
    assert!(error.contains("github_token"), "{error}");
    assert!(error.contains("\n  fix: "), "{error}");
}
