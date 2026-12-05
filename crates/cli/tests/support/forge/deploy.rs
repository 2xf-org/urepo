//! The calls of the deploy side of the simulated GitHub: deployments and
//! their states, the branch rules of each environment, the protection of
//! `main`, and requests, among them approvals. They belong to track D.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::{Answer, GitHub, not_found, ok};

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
#[derive(Default)]
pub(super) struct Held {
    /// The environments that accept branches other than `main`.
    open: Vec<String>,
    /// Whether `main` is not protected.
    unprotected: bool,
    deployments: Vec<Deployment>,
    dispatches: Vec<Value>,
    next: u64,
}

impl GitHub {
    /// Adds a deployment of `project` to `environment` at `sha` with
    /// `payload`, and each state in `states`, such as `failure` or `queued`.
    pub(crate) fn deployment(
        &self,
        project: &str,
        environment: &str,
        sha: &str,
        payload: Value,
        states: &[&str],
    ) {
        let mut state = self.state();
        let state = &mut state.deploy;
        state.next += 1;
        let id = state.next;
        state.deployments.push(Deployment {
            id,
            sha: sha.to_owned(),
            task: format!("urepo:{project}"),
            environment: environment.to_owned(),
            payload,
            states: states.iter().map(|state| (*state).to_owned()).collect(),
        });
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

    /// Adds a deployment of `project` to `environment` at `sha` that
    /// succeeded, as if an earlier urepo had made it.
    pub(crate) fn deployed(&self, project: &str, environment: &str, sha: &str) {
        let mut state = self.state();
        let state = &mut state.deploy;
        state.next += 1;
        let id = state.next;
        state.deployments.push(Deployment {
            id,
            sha: sha.to_owned(),
            task: format!("urepo:{project}"),
            environment: environment.to_owned(),
            payload: json!({"build": "0b5e", "keep": [format!("{project}/dist")]}),
            states: vec!["success".to_owned()],
        });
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

/// The answer to a call of the repository, or `None` when it is not a call
/// of the deploy side.
pub(super) fn answer(
    state: &mut Held,
    method: &str,
    segments: &[&str],
    query: &BTreeMap<&str, &str>,
    body: &Value,
) -> Option<Answer> {
    Some(match (method, segments) {
        ("GET", ["deployments"]) => {
            let task = query.get("task").copied();
            let environment = query.get("environment").copied();
            let mut found: Vec<Value> = state
                .deployments
                .iter()
                .filter(|deployment| {
                    task.is_none_or(|task| deployment.task == task)
                        && environment
                            .is_none_or(|environment| deployment.environment == environment)
                })
                .map(|deployment| {
                    json!({
                        "id": deployment.id,
                        "sha": deployment.sha,
                        "task": deployment.task,
                        "environment": deployment.environment,
                        "payload": deployment.payload,
                    })
                })
                .collect();
            found.reverse();
            ok(&json!(found))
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
            state.next += 1;
            let id = state.next;
            state.deployments.push(Deployment {
                id,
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
        ("GET", ["branches", "main", "protection"]) if !state.unprotected => {
            ok(&json!({"required_status_checks": {"strict": true, "contexts": ["result"]}}))
        }
        ("POST", ["dispatches"]) => {
            state.dispatches.push(body.clone());
            (204, Vec::new(), "application/json")
        }
        _ => return None,
    })
}
