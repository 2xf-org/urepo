//! The calls of the deploy side of the simulated GitHub: deployments and
//! their states, the runs of the deploy workflow and the deploys that they
//! wrote, the branch rules of each environment, the protection of `main`,
//! and requests, among them approvals. They belong to track D.
//!
//! Each deploy job of a test is a step of one run of the deploy workflow on
//! `main`, [`RUN`]. Its jobs write their deploys in one folder, which
//! `UREPO_DEPLOYS` names, and the artifacts of a run are the deploys in that
//! folder whose deployments name the run, one artifact for each environment
//! of them. The head commit of a run is the commit of its newest
//! deployment. A run goes on until a test ends it.

use std::collections::BTreeMap;
use std::fs;
use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use tempfile::TempDir;
use urepo_sys::percent_decode;
use zip::write::SimpleFileOptions;

use super::{Answer, GitHub, REPOSITORY, not_found, ok};

/// The run of the deploy workflow that the deploy jobs of a test are in.
/// Runs of the deploy workflow have ids from 9000, beside the check runs.
pub(crate) const RUN: &str = "9001";

/// The first id of a run of the deploy workflow.
const FIRST_RUN: u64 = 9000;

/// One deployment.
pub(super) struct Deployment {
    id: u64,
    sha: String,
    task: String,
    environment: String,
    payload: Value,
    states: Vec<String>,
}

/// What the deploy side holds.
pub(super) struct Held {
    /// The environments that accept branches other than `main`.
    open: Vec<String>,
    /// Whether `main` is not protected.
    unprotected: bool,
    deployments: Vec<Deployment>,
    dispatches: Vec<Value>,
    next: u64,
    /// The folder where the jobs write their deploys.
    deploys: TempDir,
    /// The runs that ended.
    ended: Vec<String>,
}

impl Default for Held {
    fn default() -> Self {
        Self {
            open: Vec::new(),
            unprotected: false,
            deployments: Vec::new(),
            dispatches: Vec::new(),
            next: 0,
            deploys: tempfile::tempdir().expect("a temporary folder opens"),
            ended: Vec::new(),
        }
    }
}

impl Held {
    /// Adds a deployment, and returns its id.
    fn add(&mut self, deployment: Deployment) -> u64 {
        self.next += 1;
        let id = self.next;
        self.deployments.push(Deployment { id, ..deployment });
        id
    }

    /// Each run of the deploy workflow that a deployment names, oldest
    /// first.
    fn runs(&self) -> Vec<String> {
        let mut runs: Vec<String> = self
            .deployments
            .iter()
            .filter_map(|deployment| deployment.payload["run_id"].as_str())
            .filter(|run| deploy_run(run))
            .map(str::to_owned)
            .collect();
        runs.sort_by_key(|run| run.parse::<u64>().unwrap_or_default());
        runs.dedup();
        runs
    }

    /// The head commit of the run `run`: the commit of its newest
    /// deployment, a commit of `main`.
    fn head_of(&self, run: &str) -> String {
        self.deployments
            .iter()
            .rev()
            .find(|deployment| deployment.payload["run_id"] == run)
            .map(|deployment| deployment.sha.clone())
            .unwrap_or_default()
    }

    /// The deploys in the folder that the deployments of `run` name, as
    /// `<id>.json` and their JSON.
    fn written(&self, run: &str) -> Vec<(String, Vec<u8>)> {
        self.deployments
            .iter()
            .filter(|deployment| deployment.payload["run_id"] == run)
            .filter_map(|deployment| {
                let name = format!("{}.json", deployment.id);
                let bytes = fs::read(self.deploys.path().join(&name)).ok()?;
                Some((name, bytes))
            })
            .collect()
    }
}

/// The deploy that a deploy job writes, as JSON.
fn written(
    id: u64,
    project: &str,
    environment: &str,
    sha: &str,
    payload: &Value,
    state: &str,
) -> Value {
    json!({
        "id": id.to_string(),
        "environment": environment,
        "build": {
            "project": project,
            "commit": sha,
            "digest": payload["build"],
            "keep": payload.get("keep").cloned().unwrap_or_else(|| json!([])),
            "image": payload.get("image").cloned().unwrap_or(Value::Null),
        },
        "state": state,
        "by": payload.get("by").cloned().unwrap_or(Value::Null),
        "force": payload.get("force").cloned().unwrap_or(Value::Null),
    })
}

/// The state of a deploy for the newest status of its deployment.
fn state_of(status: &str) -> &'static str {
    match status {
        "success" | "inactive" => "succeeded",
        "failure" | "error" => "failed",
        "queued" | "pending" => "waiting",
        _ => "running",
    }
}

impl GitHub {
    /// The folder where the deploy jobs write their deploys, for
    /// `UREPO_DEPLOYS`.
    pub(crate) fn deploys_folder(&self) -> PathBuf {
        self.state().deploy.deploys.path().to_path_buf()
    }

    /// Adds a deployment of `project` to `environment` at `sha` with
    /// `payload`, and each state in `states`, such as `failure` or `queued`.
    /// A payload with a build and no `run_id` is a deploy of [`RUN`], which
    /// its job wrote with the newest state. A payload that names a run is a
    /// deploy that its job did not write.
    pub(crate) fn deployment(
        &self,
        project: &str,
        environment: &str,
        sha: &str,
        mut payload: Value,
        states: &[&str],
    ) {
        let mut state = self.state();
        let held = &mut state.deploy;
        let ours = payload.get("build").is_some() && payload.get("run_id").is_none();
        if ours {
            payload["run_id"] = json!(RUN);
        }
        let id = held.add(Deployment {
            id: 0,
            sha: sha.to_owned(),
            task: format!("urepo:{project}"),
            environment: environment.to_owned(),
            payload: payload.clone(),
            states: states.iter().map(|state| (*state).to_owned()).collect(),
        });
        if ours {
            let newest = states.last().map_or("queued", |state| state);
            let deploy = written(id, project, environment, sha, &payload, state_of(newest));
            write_deploy(held.deploys.path(), id, &deploy);
        }
    }

    /// Adds a deploy of `project` to `environment` at `sha` that succeeded,
    /// as if a deploy job of [`RUN`] had made it.
    pub(crate) fn deployed(&self, project: &str, environment: &str, sha: &str) {
        let payload = json!({"build": "0b5e", "keep": [format!("{project}/dist")]});
        self.deployment(project, environment, sha, payload, &["success"]);
    }

    /// Ends the run `run` of the deploy workflow.
    pub(crate) fn end_run(&self, run: &str) {
        self.state().deploy.ended.push(run.to_owned());
    }

    /// Makes `environment` accept deploys from every branch.
    pub(crate) fn open(&self, environment: &str) {
        self.state().deploy.open.push(environment.to_owned());
    }

    /// Takes the protection of `main` away.
    pub(crate) fn unprotect_main(&self) {
        self.state().deploy.unprotected = true;
    }

    /// The deployments of `project` to `environment`, oldest first, as the
    /// commit and the last state of each.
    pub(crate) fn deployments(&self, project: &str, environment: &str) -> Vec<(String, String)> {
        let task = format!("urepo:{project}");
        self.state()
            .deploy
            .deployments
            .iter()
            .filter(|deployment| deployment.task == task && deployment.environment == environment)
            .map(|deployment| {
                (
                    deployment.sha.clone(),
                    deployment.states.last().cloned().unwrap_or_default(),
                )
            })
            .collect()
    }

    /// Every request that urepo sent, as GitHub received it.
    pub(crate) fn dispatches(&self) -> Vec<Value> {
        self.state().deploy.dispatches.clone()
    }

    /// The payload of each deployment of `project` to `environment`, oldest
    /// first.
    pub(crate) fn payloads(&self, project: &str, environment: &str) -> Vec<Value> {
        let task = format!("urepo:{project}");
        self.state()
            .deploy
            .deployments
            .iter()
            .filter(|deployment| deployment.task == task && deployment.environment == environment)
            .map(|deployment| deployment.payload.clone())
            .collect()
    }

    /// The approvals that urepo sent, as `project@environment by <login>`,
    /// in order. An approval is a request with `approve`. The deploy job
    /// that it starts takes the person from the actors of its run.
    pub(crate) fn approvals(&self) -> Vec<String> {
        self.state()
            .deploy
            .dispatches
            .iter()
            .map(|dispatch| &dispatch["client_payload"])
            .filter(|payload| payload["approve"] == true)
            .map(|payload| {
                format!(
                    "{}@{} by {}",
                    payload["project"].as_str().unwrap_or_default(),
                    payload["environment"].as_str().unwrap_or_default(),
                    payload["by"].as_str().unwrap_or("nobody")
                )
            })
            .collect()
    }

    /// The commit of the newest request, as urepo sent it.
    pub(crate) fn requested_commit(&self) -> Option<String> {
        self.state().deploy.dispatches.last().and_then(|dispatch| {
            dispatch["client_payload"]["commit"]
                .as_str()
                .map(str::to_owned)
        })
    }

    /// The requests that urepo sent, as `project@environment`, in order.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.state()
            .deploy
            .dispatches
            .iter()
            .map(|dispatch| {
                let payload = &dispatch["client_payload"];
                format!(
                    "{}@{}",
                    payload["project"].as_str().unwrap_or_default(),
                    payload["environment"].as_str().unwrap_or_default()
                )
            })
            .collect()
    }
}

/// Writes `deploy` in `folder` as a deploy job does.
fn write_deploy(folder: &Path, id: u64, deploy: &Value) {
    fs::write(
        folder.join(format!("{id}.json")),
        serde_json::to_vec(deploy).expect("a deploy is JSON"),
    )
    .expect("a deploy is written");
}

/// The zip archive of `files`, as `actions/upload-artifact` makes it.
fn archive(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, bytes) in files {
        zip.start_file(name.as_str(), SimpleFileOptions::default())
            .expect("a zip archive takes a file");
        zip.write_all(bytes).expect("a zip archive takes bytes");
    }
    zip.finish().expect("a zip archive finishes").into_inner()
}

/// Whether `id` is a run of the deploy workflow. Every other run is a run
/// of the check workflow.
fn deploy_run(id: &str) -> bool {
    id.parse::<u64>().is_ok_and(|id| id >= FIRST_RUN)
}

/// The answer to a call of the repository, or `None` when it is not a call
/// of the deploy side. It decodes the query, and gives at most 100
/// deployments in one page, as GitHub does.
pub(super) fn answer(
    state: &mut Held,
    method: &str,
    segments: &[&str],
    query: &BTreeMap<&str, &str>,
    body: &Value,
) -> Option<Answer> {
    let query: BTreeMap<&str, String> = query
        .iter()
        .map(|(name, value)| (*name, percent_decode(value)))
        .collect();
    Some(match (method, segments) {
        ("GET", ["deployments"]) => {
            let task = query.get("task");
            let environment = query.get("environment");
            let per_page: usize = query
                .get("per_page")
                .and_then(|value| value.parse().ok())
                .unwrap_or(30)
                .min(100);
            let page: usize = query
                .get("page")
                .and_then(|value| value.parse().ok())
                .unwrap_or(1);
            let mut found: Vec<Value> = state
                .deployments
                .iter()
                .filter(|deployment| {
                    task.is_none_or(|task| deployment.task == *task)
                        && environment
                            .is_none_or(|environment| deployment.environment == *environment)
                })
                .map(|deployment| {
                    json!({
                        "id": deployment.id,
                        "sha": deployment.sha,
                        "task": deployment.task,
                        "environment": deployment.environment,
                        "payload": deployment.payload,
                        "created_at": "2026-12-01T00:00:00Z",
                    })
                })
                .collect();
            found.reverse();
            let found: Vec<Value> = found
                .into_iter()
                .skip(per_page * page.saturating_sub(1))
                .take(per_page)
                .collect();
            ok(&json!(found))
        }
        ("GET", ["actions", "artifacts"]) => {
            let name = query.get("name").cloned().unwrap_or_default();
            let artifacts: Vec<Value> = state
                .runs()
                .into_iter()
                .filter(|run| {
                    state.written(run).iter().any(|(_, bytes)| {
                        let deploy: Value = serde_json::from_slice(bytes).unwrap_or_default();
                        deploy["environment"]
                            .as_str()
                            .is_some_and(|environment| name == format!("urepo-deploys-{environment}-1"))
                    })
                })
                .map(|run| {
                    json!({
                        "id": run.parse::<u64>().unwrap_or_default(),
                        "name": name,
                        "expired": false,
                        "archive_download_url": format!("/repos/{REPOSITORY}/actions/artifacts/{run}/zip"),
                        "workflow_run": {"id": run.parse::<u64>().unwrap_or_default()},
                    })
                })
                .rev()
                .collect();
            ok(&json!({"total_count": artifacts.len(), "artifacts": artifacts}))
        }
        ("GET", ["actions", "runs", id]) if deploy_run(id) => ok(&json!({
            "id": id.parse::<u64>().unwrap_or_default(),
            "path": ".github/workflows/deploy.yml",
            "head_branch": "main",
            "head_sha": state.head_of(id),
            "event": "repository_dispatch",
            "run_started_at": "2026-12-01T00:00:00Z",
            "status": if state.ended.iter().any(|ended| ended == id) { "completed" } else { "in_progress" },
        })),
        ("GET", ["actions", "artifacts", id, "zip"]) if deploy_run(id) => {
            (200, archive(&state.written(id)), "application/zip")
        }
        ("GET", ["deployments", id, "statuses"]) => {
            let states: Vec<Value> = state
                .deployments
                .iter()
                .find(|deployment| deployment.id.to_string() == *id)
                .and_then(|deployment| deployment.states.last())
                .map(|state| json!({"state": state}))
                .into_iter()
                .collect();
            ok(&json!(states))
        }
        ("POST", ["deployments"]) => {
            let id = state.add(Deployment {
                id: 0,
                sha: body["ref"].as_str().unwrap_or_default().to_owned(),
                task: body["task"].as_str().unwrap_or_default().to_owned(),
                environment: body["environment"].as_str().unwrap_or_default().to_owned(),
                payload: body["payload"].clone(),
                states: Vec::new(),
            });
            (
                201,
                serde_json::to_vec(&json!({"id": id})).unwrap_or_default(),
                "application/json",
            )
        }
        ("POST", ["deployments", id, "statuses"]) => {
            let Some(deployment) = state
                .deployments
                .iter_mut()
                .find(|deployment| deployment.id.to_string() == *id)
            else {
                return Some(not_found());
            };
            deployment
                .states
                .push(body["state"].as_str().unwrap_or_default().to_owned());
            (201, b"{}".to_vec(), "application/json")
        }
        ("GET", ["environments", environment]) => {
            let policy = if state.open.iter().any(|open| open == environment) {
                Value::Null
            } else {
                json!({"protected_branches": false, "custom_branch_policies": true})
            };
            ok(&json!({"name": environment, "deployment_branch_policy": policy}))
        }
        ("GET", ["environments", environment, "deployment-branch-policies"]) => {
            let policies = if state.open.iter().any(|open| open == environment) {
                json!([])
            } else {
                json!([{"name": "main", "type": "branch"}])
            };
            ok(
                &json!({"total_count": policies.as_array().map_or(0, Vec::len), "branch_policies": policies}),
            )
        }
        ("GET", ["branches", "main"]) => {
            ok(&json!({"name": "main", "protected": !state.unprotected}))
        }
        ("POST", ["dispatches"]) => {
            state.dispatches.push(body.clone());
            (204, Vec::new(), "application/json")
        }
        _ => return None,
    })
}
