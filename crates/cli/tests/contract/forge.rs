//! A simulated GitHub on a local port: it keeps marks, deployments,
//! requests, and the branch rules of each environment, and answers the REST
//! calls of `urepo-forge-github`.
//!
//! It starts as a copy of `tests/acceptance/github.rs`, which the contracts
//! do not edit, and adds marks that failed or come from a branch, the
//! deployments of any state and payload, and the branch rules.

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Cursor, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::{Value, json};
use zip::write::SimpleFileOptions;

/// The repository that the simulated GitHub holds.
pub(crate) const REPOSITORY: &str = "acme/acme";

/// One check run.
struct Run {
    sha: String,
    branch: String,
    event: String,
    marks: Value,
}

/// One deployment.
struct Deployment {
    id: u64,
    sha: String,
    task: String,
    environment: String,
    payload: Value,
    states: Vec<String>,
}

/// What the simulated GitHub holds.
#[derive(Default)]
struct State {
    /// Each check run: its commit, its branch, its event, and its marks. A
    /// run has its place in this list, from 1, as its id.
    marks: Vec<Run>,
    /// The environments that accept branches other than `main`.
    open: Vec<String>,
    /// Whether `main` is not protected.
    unprotected: bool,
    deployments: Vec<Deployment>,
    dispatches: Vec<Value>,
    next: u64,
}

/// A simulated GitHub that serves until the test ends.
pub(crate) struct GitHub {
    address: String,
    state: Arc<Mutex<State>>,
}

impl GitHub {
    /// Starts it on a free local port.
    pub(crate) fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a local port is free");
        let address = format!(
            "http://{}",
            listener.local_addr().expect("the port has an address")
        );
        let state: Arc<Mutex<State>> = Arc::default();
        let served = Arc::clone(&state);
        let base = address.clone();
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                serve(stream, &served, &base);
            }
        });
        Self { address, state }
    }

    /// The address of the API.
    pub(crate) fn address(&self) -> &str {
        &self.address
    }

    /// Plays a check of `sha` on `main` that marks each of `projects` as
    /// passed.
    pub(crate) fn mark(&self, sha: &str, projects: &[&str]) {
        let marks: Vec<(&str, &str)> = projects
            .iter()
            .map(|project| (*project, "passed"))
            .collect();
        self.mark_states(sha, &marks);
    }

    /// Plays a check of `sha` on `main` that marks each project with its
    /// state, `passed` or `failed`.
    pub(crate) fn mark_states(&self, sha: &str, marks: &[(&str, &str)]) {
        self.mark_on(sha, "main", "push", marks);
    }

    /// Plays a check of `sha` on `branch` for `event`, with its marks.
    pub(crate) fn mark_on(&self, sha: &str, branch: &str, event: &str, marks: &[(&str, &str)]) {
        let marks: BTreeMap<&str, &str> = marks.iter().copied().collect();
        self.state().marks.push(Run {
            sha: sha.to_owned(),
            branch: branch.to_owned(),
            event: event.to_owned(),
            marks: json!(marks),
        });
    }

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
        self.state().open.push(environment.to_owned());
    }

    /// Takes the protection of `main` away.
    pub(crate) fn unprotect_main(&self) {
        self.state().unprotected = true;
    }

    /// The deployments of `project` to `environment`, oldest first, as the
    /// commit and the last state of each.
    pub(crate) fn deployments(&self, project: &str, environment: &str) -> Vec<(String, String)> {
        let task = format!("urepo:{project}");
        self.state()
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
        self.state().dispatches.clone()
    }

    /// Adds a deployment of `project` to `environment` at `sha` that
    /// succeeded, as if an earlier urepo had made it.
    pub(crate) fn deployed(&self, project: &str, environment: &str, sha: &str) {
        let mut state = self.state();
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

    /// The commit of the newest request, as urepo sent it.
    pub(crate) fn requested_commit(&self) -> Option<String> {
        self.state().dispatches.last().and_then(|dispatch| {
            dispatch["client_payload"]["commit"]
                .as_str()
                .map(str::to_owned)
        })
    }

    /// The requests that urepo sent, as `project@environment`, in order.
    pub(crate) fn requests(&self) -> Vec<String> {
        self.state()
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

    fn state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state
            .lock()
            .expect("the simulated GitHub never panics while it holds its state")
    }
}

/// Answers one connection.
fn serve(stream: TcpStream, state: &Mutex<State>, base: &str) {
    let mut reader = BufReader::new(&stream);
    let mut line = String::new();
    if reader.read_line(&mut line).is_err() {
        return;
    }
    let mut parts = line.split_whitespace();
    let method = parts.next().unwrap_or_default().to_owned();
    let target = parts.next().unwrap_or_default().to_owned();
    let mut length = 0;
    loop {
        let mut header = String::new();
        if reader.read_line(&mut header).is_err() || header.trim().is_empty() {
            break;
        }
        if let Some((name, value)) = header.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap_or(0);
        }
    }
    let mut body = vec![0; length];
    if reader.read_exact(&mut body).is_err() {
        return;
    }
    let body: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let (status, answer, kind) = {
        let mut state = state
            .lock()
            .expect("the simulated GitHub never panics while it holds its state");
        answer(&mut state, &method, &target, &body, base)
    };
    let mut stream = stream;
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&answer);
}

/// The status, the body, and the content type of the answer to one call.
fn answer(
    state: &mut State,
    method: &str,
    target: &str,
    body: &Value,
    base: &str,
) -> (u16, Vec<u8>, &'static str) {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query: BTreeMap<&str, &str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let repository = format!("/repos/{REPOSITORY}");
    let Some(rest) = path.strip_prefix(&repository) else {
        if let Some(Run { marks, .. }) = path
            .strip_prefix("/artifacts/")
            .and_then(|rest| rest.strip_suffix("/zip"))
            .and_then(|id| run(state, id))
        {
            return (200, archive(marks), "application/zip");
        }
        return not_found();
    };
    let segments: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
    match (method, segments.as_slice()) {
        ("GET", ["actions", "runs"]) => {
            let sha = query.get("head_sha").copied().unwrap_or_default();
            let mut runs: Vec<Value> = state
                .marks
                .iter()
                .enumerate()
                .filter(|(_, run)| run.sha == sha)
                .map(|(index, run)| {
                    json!({"id": index + 1, "path": ".github/workflows/check.yml", "head_sha": run.sha, "head_branch": run.branch, "event": run.event})
                })
                .collect();
            runs.reverse();
            ok(&json!({"workflow_runs": runs}))
        }
        ("GET", ["actions", "runs", id, "artifacts"]) if run(state, id).is_some() => {
            ok(&json!({"artifacts": [{
                "name": "urepo-marks",
                "expired": false,
                "archive_download_url": format!("{base}/artifacts/{id}/zip"),
            }]}))
        }
        ("GET", ["deployments"]) => {
            let task = query.get("task").copied().unwrap_or_default();
            let environment = query.get("environment").copied().unwrap_or_default();
            let mut found: Vec<Value> = state
                .deployments
                .iter()
                .filter(|deployment| deployment.task == task && deployment.environment == environment)
                .map(|deployment| json!({"id": deployment.id, "sha": deployment.sha, "payload": deployment.payload}))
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
                return not_found();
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
        _ => not_found(),
    }
}

/// The check run with the id `id`.
fn run<'state>(state: &'state State, id: &str) -> Option<&'state Run> {
    let index: usize = id.parse().ok()?;
    state.marks.get(index.checked_sub(1)?)
}

fn ok(value: &Value) -> (u16, Vec<u8>, &'static str) {
    (
        200,
        serde_json::to_vec(value).unwrap_or_default(),
        "application/json",
    )
}

fn not_found() -> (u16, Vec<u8>, &'static str) {
    (
        404,
        br#"{"message": "Not Found"}"#.to_vec(),
        "application/json",
    )
}

/// The zip archive of the artifact `urepo-marks`, as the check workflow
/// uploads it.
fn archive(marks: &Value) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    zip.start_file("marks.json", SimpleFileOptions::default())
        .expect("a zip archive takes a file");
    zip.write_all(&serde_json::to_vec(marks).unwrap_or_default())
        .expect("a zip archive takes bytes");
    zip.finish().expect("a zip archive finishes").into_inner()
}
