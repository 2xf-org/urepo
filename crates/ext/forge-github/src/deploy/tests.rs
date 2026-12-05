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
    world.set_variable("GITHUB_RUN_ID", "77");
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
        json!({"build": "b2", "keep": ["c/dist"], "image": null, "by": null, "force": null, "run_id": "77"}),
        "the payload names the run, for the job finish"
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
    assert_eq!(finish["permissions"], json!({"deployments": "write"}));
    assert_eq!(finish["environment"], Value::Null, "finish gets no secret");
    let step = &finish["steps"][0];
    assert_eq!(step["env"]["RUN"], "${{ github.run_id }}");
    assert_eq!(step["env"]["GITHUB_TOKEN"], "${{ github.token }}");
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
