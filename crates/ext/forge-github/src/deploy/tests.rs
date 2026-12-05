//! The tests of the deploy workflow, the record, requests, and the facts of a job.

use std::collections::BTreeMap;
use std::path::Path;

use serde_json::json;
use urepo_api::{
    Build, Config, DeployConfig, DeployRecord, DeployState, Environment, ForgeChecks, ForgeDeploys,
    Job, Project, Request, Workspace,
};
use urepo_sys::sim::World;

use crate::GitHub;
use crate::tests::{acme, checks, commit, json_answer, parsed, world};

#[test]
fn deployments_read_with_their_newest_state_and_build() {
    let answers = BTreeMap::from([
        json_answer(
            "GET /repos/acme/acme/deployments?task=urepo:c&environment=qa&per_page=100",
            &json!([
                {"id": 2, "sha": "3e1f0c2", "payload": {"build": "b2", "keep": ["c/dist"]}},
                {"id": 1, "sha": "8d2c7f0", "payload": {"build": "b1", "keep": ["c/dist"]}},
            ]),
        ),
        json_answer(
            "GET /repos/acme/acme/deployments/2/statuses?per_page=1",
            &json!([{"state": "failure"}]),
        ),
        json_answer(
            "GET /repos/acme/acme/deployments/1/statuses?per_page=1",
            &json!([{"state": "inactive"}]),
        ),
    ]);
    let (mut world, _) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let deployments = world
        .run(async |sys| forge.record(sys, "c", "qa").await)
        .finished()
        .unwrap()
        .unwrap();
    let found: Vec<(&str, &str, &str, DeployState)> = deployments
        .iter()
        .map(|deployment| {
            (
                deployment.id.as_str(),
                deployment.build.commit.as_str(),
                deployment.build.digest.as_str(),
                deployment.state,
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("2", "3e1f0c2", "b2", DeployState::Failed),
            ("1", "8d2c7f0", "b1", DeployState::Succeeded)
        ]
    );
    assert_eq!(deployments[0].build.keep, ["c/dist"]);
    assert_eq!(deployments[0].build.project, "c");
    assert_eq!(deployments[0].environment, "qa");
}

#[test]
fn a_deploy_record_without_a_build_is_refused() {
    for payload in [
        json!({"build": null}),
        json!({"build": "", "keep": ["c/dist"]}),
        json!({"build": "b2"}),
        json!({"build": "b2", "keep": []}),
        json!({"build": "b2", "keep": [3]}),
        json!({"build": "b2", "keep": [], "image": 3}),
    ] {
        let answers = BTreeMap::from([
            json_answer(
                "GET /repos/acme/acme/deployments?task=urepo:c&environment=qa&per_page=100",
                &json!([{"id": 2, "sha": "3e1f0c2", "payload": payload}]),
            ),
            json_answer(
                "GET /repos/acme/acme/deployments/2/statuses?per_page=1",
                &json!([{"state": "success"}]),
            ),
        ]);
        let (mut world, _) = world(answers);
        let forge = GitHub::new(Path::new("/work/acme"));
        let error = world
            .run(async |sys| forge.record(sys, "c", "qa").await)
            .finished()
            .unwrap()
            .unwrap_err();
        assert!(
            error
                .to_string()
                .starts_with("the GitHub deployment 2 of c to qa names no build"),
            "{payload}: {error}"
        );
    }
}

#[test]
fn a_deployment_of_another_tool_is_left_out() {
    let answers = BTreeMap::from([json_answer(
        "GET /repos/acme/acme/deployments?task=urepo:c&environment=qa&per_page=100",
        &json!([{"id": 2, "sha": "3e1f0c2", "payload": {"request": null}}]),
    )]);
    let (mut world, seen) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let deployments = world
        .run(async |sys| forge.record(sys, "c", "qa").await)
        .finished()
        .unwrap()
        .unwrap();
    assert!(deployments.is_empty());
    assert_eq!(seen.lock().unwrap().len(), 1);
}

#[test]
fn a_deploy_is_a_deployment_with_its_states() {
    let answers = BTreeMap::from([
        json_answer("POST /repos/acme/acme/deployments", &json!({"id": 42})),
        json_answer(
            "POST /repos/acme/acme/deployments/42/statuses",
            &json!({"id": 1}),
        ),
    ]);
    let (mut world, seen) = world(answers);
    let forge = GitHub::new(Path::new("/work/acme"));
    let build = Build {
        project: "c".to_owned(),
        commit: commit(),
        digest: "b2".to_owned(),
        keep: vec!["c/dist".to_owned()],
        image: None,
    };
    world
        .run(async |sys| {
            let deployment = DeployRecord {
                id: String::new(),
                environment: "dev".to_owned(),
                build: build.clone(),
                state: DeployState::Running,
                by: None,
                force: None,
            };
            let id = forge.add_record(sys, &deployment).await.unwrap();
            assert_eq!(id, "42");
            forge
                .set_state(sys, &id, DeployState::Succeeded)
                .await
                .unwrap();
        })
        .finished()
        .unwrap();
    let seen = seen.lock().unwrap();
    assert_eq!(seen[0].call, "POST /repos/acme/acme/deployments");
    assert_eq!(seen[0].body["ref"], commit().as_str());
    assert_eq!(seen[0].body["task"], "urepo:c");
    assert_eq!(seen[0].body["environment"], "dev");
    assert_eq!(
        seen[0].body["payload"],
        json!({"build": "b2", "keep": ["c/dist"], "image": null, "by": null, "force": null})
    );
    assert_eq!(seen[0].body["required_contexts"], json!([]));
    assert_eq!(seen[1].body, json!({"state": "in_progress"}));
    assert_eq!(seen[2].body, json!({"state": "success"}));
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
        approve: false,
        force: None,
        by: None,
    };
    world
        .run(async |sys| forge.request(sys, &request).await)
        .finished()
        .unwrap()
        .unwrap();
    assert_eq!(
        seen.lock().unwrap()[0].body,
        json!({"event_type": "urepo-deploy", "client_payload": {"project": "c", "environment": "qa", "commit": commit().as_str()}})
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
    let restore = "          key: urepo-${{ runner.os }}-site-${{ github.sha }}\n          restore-keys: urepo-${{ runner.os }}-site-\n";
    assert_eq!(text.matches(restore).count(), 3, "one in each job");
    assert!(!text.contains("-design-"), "design is not deployed");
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
fn each_deploy_job_runs_in_its_environment_in_a_queue_with_its_own_secrets() {
    let text = checks(&mut World::new(5), &acme()).remove(1).text;
    let workflow = parsed(&text);
    assert_eq!(workflow["permissions"], json!({"contents": "read"}));
    assert!(
        !workflow["on"]
            .as_object()
            .unwrap()
            .contains_key("pull_request_target")
    );
    let plan = &workflow["jobs"]["plan"];
    assert!(
        plan["if"]
            .as_str()
            .unwrap()
            .starts_with("github.ref == 'refs/heads/main' && "),
        "only main deploys: {plan}"
    );
    for environment in ["dev", "qa", "prod"] {
        let job = &workflow["jobs"][format!("deploy-{environment}")];
        assert_eq!(
            job["environment"],
            json!({"name": environment, "deployment": false}),
            "{environment}"
        );
        assert_eq!(
            job["concurrency"],
            json!({
                "group": format!("deploy-${{{{ needs.plan.outputs.project }}}}-{environment}"),
                "cancel-in-progress": false,
                "queue": "max",
            }),
            "a request for {environment} waits its turn and is never cancelled"
        );
        assert_eq!(
            job["permissions"],
            json!({"contents": "read", "actions": "read", "deployments": "write"}),
            "{environment}"
        );
        let deploy = job["steps"]
            .as_array()
            .unwrap()
            .iter()
            .find(|step| step["id"] == "deploy")
            .unwrap();
        assert_eq!(
            deploy["env"]["SECRETS"], "${{ toJSON(secrets) }}",
            "{environment}"
        );
    }
    assert_eq!(
        text.matches("secrets").count(),
        3,
        "only the deploy steps read secrets"
    );
}
