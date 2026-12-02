//! A simulated GitHub: the REST endpoints that urepo's `github` extension
//! uses, over state that lives in the world.
//!
//! Serve it at the origin of the API, such as `https://api.github.test/`, and
//! point `GITHUB_API_URL` there. It answers like GitHub does where urepo
//! depends on it: newest first, pages announced by a `Link` header, a
//! success status that marks the environment's earlier successes *inactive*
//! unless the request turns that off, a branch or a pull request that
//! already exists refused with 422, and a missing or wrong token with 401.
//! It is a model of the documented endpoints, not a recording of the real
//! service.

use std::collections::{BTreeMap, BTreeSet};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use serde_json::{Value, json};
use urepo_sys::sim::Service;
use urepo_sys::{Method, Request, Response, Timestamp, percent_decode, percent_encode};

use super::conditions;

/// A deployment record and the statuses set on it, oldest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubDeployment {
    /// Its identifier, which grows with each record.
    pub(crate) id: u64,
    /// Its environment name, such as `prod:hub`.
    pub(crate) environment: String,
    /// The commit it deploys.
    pub(crate) commit: String,
    /// When it was created.
    pub(crate) created: Timestamp,
    /// The statuses set on it, oldest first.
    pub(crate) statuses: Vec<GitHubStatus>,
}

/// One status of a deployment record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubStatus {
    /// Its identifier.
    pub(crate) id: u64,
    /// `in_progress`, `success`, `failure`, `inactive` and the other
    /// states GitHub documents.
    pub(crate) state: String,
    /// When it was set.
    pub(crate) at: Timestamp,
}

/// A pull request with its reviews.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubPullRequest {
    /// Its number.
    pub(crate) number: u64,
    /// The account that opened it.
    pub(crate) author: String,
    /// Its title.
    pub(crate) title: String,
    /// Its body.
    pub(crate) body: String,
    /// The branch it merges into.
    pub(crate) base: String,
    /// The branch it comes from.
    pub(crate) branch: String,
    /// Its final commit.
    pub(crate) head: String,
    /// The commit it was merged as, and when, or `None` while it is open.
    pub(crate) merged: Option<(String, Timestamp)>,
    /// Its reviews, oldest first.
    pub(crate) reviews: Vec<GitHubReview>,
}

/// A review of a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubReview {
    /// Its identifier.
    pub(crate) id: u64,
    /// The account that reviewed.
    pub(crate) reviewer: String,
    /// `APPROVED`, `CHANGES_REQUESTED`, `COMMENTED` or `DISMISSED`.
    pub(crate) state: String,
    /// The commit it reviewed.
    pub(crate) commit: String,
}

/// A comment on a pull request.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubComment {
    /// Its identifier.
    pub(crate) id: u64,
    /// The pull request it is on.
    pub(crate) pull_request: u64,
    /// Its text.
    pub(crate) body: String,
}

/// A request to run a workflow.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitHubDispatch {
    /// The workflow file, such as `release.yml`.
    pub(crate) workflow: String,
    /// The branch it runs on.
    pub(crate) branch: String,
    /// The inputs it was given.
    pub(crate) inputs: BTreeMap<String, String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct File {
    content: String,
    sha: String,
}

/// One repository on a simulated GitHub, and the one token that may use it.
pub(crate) struct GitHub {
    pub(super) repository: String,
    token: String,
    login: String,
    default_branch: String,
    page_size: usize,
    denied: Vec<(Method, String)>,
    workflows: BTreeMap<String, BTreeSet<String>>,
    next_id: u64,
    commits: BTreeMap<String, String>,
    branches: BTreeMap<String, String>,
    files: BTreeMap<(String, String), File>,
    pulls: Vec<GitHubPullRequest>,
    pub(super) teams: BTreeSet<(String, String)>,
    deployments: Vec<GitHubDeployment>,
    comments: Vec<GitHubComment>,
    dispatches: Vec<GitHubDispatch>,
    pub(super) conditions: conditions::Conditions,
}

impl GitHub {
    /// A repository `owner/name` that answers requests carrying `token`.
    /// The token acts as the account `urepo[bot]`, and the default branch
    /// is `main`.
    #[must_use]
    pub(crate) fn new(repository: impl Into<String>, token: impl Into<String>) -> Self {
        Self {
            repository: repository.into(),
            token: token.into(),
            login: "urepo[bot]".to_owned(),
            default_branch: "main".to_owned(),
            page_size: 100,
            denied: Vec::new(),
            workflows: BTreeMap::new(),
            next_id: 1000,
            commits: BTreeMap::new(),
            branches: BTreeMap::new(),
            files: BTreeMap::new(),
            pulls: Vec::new(),
            teams: BTreeSet::new(),
            deployments: Vec::new(),
            comments: Vec::new(),
            dispatches: Vec::new(),
            conditions: conditions::Conditions::default(),
        }
    }

    /// Makes the token act as `login`, who opens pull requests and writes
    /// comments.
    #[must_use]
    pub(crate) fn acting_as(mut self, login: impl Into<String>) -> Self {
        self.login = login.into();
        self
    }

    /// Makes no page longer than `size` items, whatever `per_page` asks, so
    /// that a test can make a short list span pages.
    #[must_use]
    pub(crate) const fn with_page_size(mut self, size: usize) -> Self {
        self.page_size = size;
        self
    }

    /// Refuses with 403 every request of `method` whose path begins with
    /// `prefix`, as GitHub does when an app lacks a permission.
    pub(crate) fn deny(&mut self, method: Method, prefix: impl Into<String>) {
        self.denied.push((method, prefix.into()));
    }

    /// Declares a workflow file that accepts these inputs. A dispatch of an
    /// undeclared workflow gets 404, and one with another input gets 422.
    pub(crate) fn workflow<'name>(
        &mut self,
        file: impl Into<String>,
        inputs: impl IntoIterator<Item = &'name str>,
    ) {
        self.workflows
            .insert(file.into(), inputs.into_iter().map(str::to_owned).collect());
    }

    /// Adds a commit written by `author`.
    pub(crate) fn commit(&mut self, commit: impl Into<String>, author: impl Into<String>) {
        self.commits.insert(commit.into(), author.into());
    }

    /// Points `branch` at a commit, which `commit` must have added.
    pub(crate) fn branch(&mut self, branch: impl Into<String>, commit: impl Into<String>) {
        self.branches.insert(branch.into(), commit.into());
    }

    /// Puts a file on `branch`.
    pub(crate) fn file(
        &mut self,
        branch: impl Into<String>,
        path: impl Into<String>,
        content: impl Into<String>,
    ) {
        let content = content.into();
        let sha = blob_sha(&content);
        self.files
            .insert((branch.into(), path.into()), File { content, sha });
    }

    /// Opens a pull request from `branch` into `base`, whose final commit is
    /// `head`.
    pub(crate) fn open_pull_request(
        &mut self,
        number: u64,
        author: impl Into<String>,
        branch: impl Into<String>,
        head: impl Into<String>,
    ) {
        self.pulls.push(GitHubPullRequest {
            number,
            author: author.into(),
            title: String::new(),
            body: String::new(),
            base: self.default_branch.clone(),
            branch: branch.into(),
            head: head.into(),
            merged: None,
            reviews: Vec::new(),
        });
    }

    /// Merges pull request `number` as `commit` at `at`.
    ///
    /// # Panics
    ///
    /// When the pull request does not exist, which is a mistake of the test.
    pub(crate) fn merge(&mut self, number: u64, commit: impl Into<String>, at: Timestamp) {
        self.pull_mut(number).merged = Some((commit.into(), at));
    }

    /// Adds a review with `state` by `reviewer` of `commit`.
    ///
    /// # Panics
    ///
    /// When the pull request does not exist, which is a mistake of the test.
    pub(crate) fn review(
        &mut self,
        number: u64,
        reviewer: impl Into<String>,
        state: impl Into<String>,
        commit: impl Into<String>,
    ) {
        let id = self.take_id();
        self.pull_mut(number).reviews.push(GitHubReview {
            id,
            reviewer: reviewer.into(),
            state: state.into(),
            commit: commit.into(),
        });
    }

    /// Makes `account` a member of `team`, written `organization/team`.
    pub(crate) fn team_member(&mut self, team: impl Into<String>, account: impl Into<String>) {
        self.teams.insert((team.into(), account.into()));
    }

    /// Every deployment record, oldest first.
    #[must_use]
    pub(crate) fn deployments(&self) -> &[GitHubDeployment] {
        &self.deployments
    }

    /// Every pull request, oldest first.
    #[must_use]
    pub(crate) fn pull_requests(&self) -> &[GitHubPullRequest] {
        &self.pulls
    }

    /// Every comment on a pull request, oldest first.
    #[must_use]
    pub(crate) fn comments(&self) -> &[GitHubComment] {
        &self.comments
    }

    /// Every workflow dispatch, oldest first.
    #[must_use]
    pub(crate) fn dispatches(&self) -> &[GitHubDispatch] {
        &self.dispatches
    }

    /// The commit `branch` points at.
    #[must_use]
    pub(crate) fn branch_head(&self, branch: &str) -> Option<&str> {
        self.branches.get(branch).map(String::as_str)
    }

    /// The text of the file at `path` on `branch`.
    #[must_use]
    pub(crate) fn read_file(&self, branch: &str, path: &str) -> Option<&str> {
        self.files
            .get(&(branch.to_owned(), path.to_owned()))
            .map(|file| file.content.as_str())
    }

    fn pull_mut(&mut self, number: u64) -> &mut GitHubPullRequest {
        self.pulls
            .iter_mut()
            .find(|pull| pull.number == number)
            .expect("the test names a pull request it opened")
    }

    fn take_id(&mut self) -> u64 {
        self.next_id += 1;
        self.next_id
    }

    /// The full name of a commit that `reference` names: a branch, a commit,
    /// or the start of one.
    fn resolve(&self, reference: &str) -> Option<String> {
        if let Some(head) = self.branches.get(reference) {
            return Some(head.clone());
        }
        let mut matches = self
            .commits
            .keys()
            .filter(|commit| commit.starts_with(reference));
        let first = matches.next()?;
        (reference.len() >= 4 && matches.next().is_none()).then(|| first.clone())
    }
}

impl Service for GitHub {
    fn answer(&mut self, request: &Request, at: Timestamp) -> Response {
        let target = Target::of(request);
        let bearer = format!("Bearer {}", self.token);
        let authorized = request.header("authorization") == Some(bearer.as_str());
        if !authorized {
            return failure(401, "Bad credentials");
        }
        if self
            .denied
            .iter()
            .any(|(method, prefix)| *method == request.method && target.path.starts_with(prefix))
        {
            return failure(403, "Resource not accessible by integration");
        }
        let method = request.method;
        let body: Value = if matches!(method, Method::Get | Method::Head) || request.body.is_empty()
        {
            Value::Null
        } else {
            serde_json::from_slice(&request.body).unwrap_or(Value::Null)
        };
        let owned_segments: Vec<String> = target.segments();
        let segments: Vec<&str> = owned_segments.iter().map(String::as_str).collect();
        if method == Method::Get
            && let Some(response) = self.conditions_route(&segments, &target)
        {
            return response;
        }
        match segments.as_slice() {
            ["orgs", organization, "teams", team, "memberships", account] => {
                let member = self
                    .teams
                    .contains(&(format!("{organization}/{team}"), (*account).to_owned()));
                if member && method == Method::Get {
                    reply(200, &json!({"state": "active", "role": "member"}))
                } else {
                    failure(404, "Not Found")
                }
            }
            ["repos", owner, name, rest @ ..] if format!("{owner}/{name}") == self.repository => {
                self.repository_route(method, rest, &target, &body, at)
            }
            _ => failure(404, "Not Found"),
        }
    }
}

impl GitHub {
    fn repository_route(
        &mut self,
        method: Method,
        rest: &[&str],
        target: &Target,
        body: &Value,
        at: Timestamp,
    ) -> Response {
        if method == Method::Get
            && let Some(response) = self.conditions_repository_route(rest, target)
        {
            return response;
        }
        match (method, rest) {
            (Method::Get, []) => reply(
                200,
                &json!({"default_branch": self.default_branch,
                        "owner": {"login": self.repository.split('/').next().unwrap_or_default(),
                                  "type": "Organization"}}),
            ),
            (Method::Get, ["deployments"]) => self.list_deployments(target),
            (Method::Post, ["deployments"]) => self.create_deployment(body, at),
            (Method::Get, ["deployments", id, "statuses"]) => self.list_statuses(id, target),
            (Method::Post, ["deployments", id, "statuses"]) => self.create_status(id, body, at),
            (Method::Get, ["branches", branch @ ..]) => self.show_branch(&branch.join("/")),
            (Method::Get, ["commits", reference]) => self.show_commit(reference),
            (Method::Get, ["commits", reference, "pulls"]) => self.pulls_of(reference, target),
            (Method::Get, ["pulls", number, "reviews"]) => self.list_reviews(number, target),
            (Method::Post, ["pulls"]) => self.create_pull_request(body),
            (Method::Get, ["git", "ref", "heads", branch @ ..]) => {
                self.show_reference(&branch.join("/"))
            }
            (Method::Post, ["git", "refs"]) => self.create_reference(body),
            (Method::Get, ["contents", path @ ..]) => self.show_file(&path.join("/"), target),
            (Method::Put, ["contents", path @ ..]) => self.write_file(&path.join("/"), body),
            (Method::Post, ["actions", "workflows", file, "dispatches"]) => {
                self.dispatch(file, body)
            }
            (Method::Get, ["issues", number, "comments"]) => self.list_comments(number, target),
            (Method::Post, ["issues", number, "comments"]) => self.create_comment(number, body),
            (Method::Patch, ["issues", "comments", id]) => self.edit_comment(id, body),
            _ => failure(404, "Not Found"),
        }
    }

    fn list_deployments(&self, target: &Target) -> Response {
        let environment = target.query("environment");
        let items = self
            .deployments
            .iter()
            .rev()
            .filter(|deployment| environment.is_none_or(|name| deployment.environment == name))
            .map(|deployment| {
                json!({
                    "id": deployment.id,
                    "sha": deployment.commit,
                    "ref": deployment.commit,
                    "environment": deployment.environment,
                    "created_at": deployment.created.to_string(),
                })
            })
            .collect();
        self.page(items, target)
    }

    fn create_deployment(&mut self, body: &Value, at: Timestamp) -> Response {
        let (Some(reference), Some(environment)) = (
            body["ref"].as_str(),
            body["environment"].as_str().filter(|name| !name.is_empty()),
        ) else {
            return invalid("Validation Failed", "deployment", "ref and environment");
        };
        let Some(commit) = self.resolve(reference) else {
            return failure(422, &format!("No ref found for: {reference}"));
        };
        let id = self.take_id();
        self.deployments.push(GitHubDeployment {
            id,
            environment: environment.to_owned(),
            commit: commit.clone(),
            created: at,
            statuses: Vec::new(),
        });
        reply(
            201,
            &json!({"id": id, "sha": commit, "ref": reference, "environment": environment,
                    "created_at": at.to_string()}),
        )
    }

    fn list_statuses(&self, id: &str, target: &Target) -> Response {
        let Some(deployment) = self.deployment(id) else {
            return failure(404, "Not Found");
        };
        let items = deployment
            .statuses
            .iter()
            .rev()
            .map(|status| {
                json!({"id": status.id, "state": status.state, "created_at": status.at.to_string()})
            })
            .collect();
        self.page(items, target)
    }

    fn create_status(&mut self, id: &str, body: &Value, at: Timestamp) -> Response {
        let Some(state) = body["state"].as_str() else {
            return invalid("Validation Failed", "deployment_status", "state");
        };
        const STATES: [&str; 7] = [
            "error",
            "failure",
            "inactive",
            "in_progress",
            "queued",
            "pending",
            "success",
        ];
        if !STATES.contains(&state) {
            return invalid("Validation Failed", "deployment_status", "state");
        }
        let Some(index) = id
            .parse::<u64>()
            .ok()
            .and_then(|id| self.deployments.iter().position(|record| record.id == id))
        else {
            return failure(404, "Not Found");
        };
        let status_id = self.take_id();
        let status = GitHubStatus {
            id: status_id,
            state: state.to_owned(),
            at,
        };
        let environment = self.deployments[index].environment.clone();
        self.deployments[index].statuses.push(status);
        if state == "success" && body["auto_inactive"].as_bool() != Some(false) {
            self.make_earlier_successes_inactive(index, &environment, at);
        }
        reply(
            201,
            &json!({"id": status_id, "state": state, "created_at": at.to_string()}),
        )
    }

    /// What GitHub does on its own: a new success makes every earlier
    /// deployment of the environment that last succeeded *inactive*.
    fn make_earlier_successes_inactive(&mut self, newest: usize, environment: &str, at: Timestamp) {
        let earlier: Vec<usize> = (0..self.deployments.len())
            .filter(|index| {
                let record = &self.deployments[*index];
                *index != newest
                    && record.environment == environment
                    && record
                        .statuses
                        .last()
                        .is_some_and(|status| status.state == "success")
            })
            .collect();
        for index in earlier {
            let id = self.take_id();
            self.deployments[index].statuses.push(GitHubStatus {
                id,
                state: "inactive".to_owned(),
                at,
            });
        }
    }

    fn deployment(&self, id: &str) -> Option<&GitHubDeployment> {
        let id: u64 = id.parse().ok()?;
        self.deployments.iter().find(|record| record.id == id)
    }

    fn show_branch(&self, branch: &str) -> Response {
        self.branches.get(branch).map_or_else(
            || failure(404, "Branch not found"),
            |commit| reply(200, &json!({"name": branch, "commit": {"sha": commit}})),
        )
    }

    fn show_reference(&self, branch: &str) -> Response {
        self.branches.get(branch).map_or_else(
            || failure(404, "Not Found"),
            |commit| {
                reply(
                    200,
                    &json!({"ref": format!("refs/heads/{branch}"), "object": {"sha": commit}}),
                )
            },
        )
    }

    fn create_reference(&mut self, body: &Value) -> Response {
        let (Some(reference), Some(sha)) = (body["ref"].as_str(), body["sha"].as_str()) else {
            return invalid("Validation Failed", "Reference", "ref and sha");
        };
        let Some(branch) = reference.strip_prefix("refs/heads/") else {
            return invalid("Validation Failed", "Reference", "ref");
        };
        if self.branches.contains_key(branch) {
            return failure(422, "Reference already exists");
        }
        if !self.commits.contains_key(sha) {
            return failure(422, "Object does not exist");
        }
        self.branches.insert(branch.to_owned(), sha.to_owned());
        let inherited: Vec<_> = self
            .files
            .iter()
            .filter(|((from, _), _)| {
                self.branches.get(from) == Some(&sha.to_owned()) && from != branch
            })
            .map(|((_, path), file)| (path.clone(), file.clone()))
            .collect();
        for (path, file) in inherited {
            self.files.insert((branch.to_owned(), path), file);
        }
        reply(201, &json!({"ref": reference, "object": {"sha": sha}}))
    }

    fn show_commit(&self, reference: &str) -> Response {
        let Some(commit) = self.resolve(reference) else {
            return failure(404, "No commit found for SHA");
        };
        let author = &self.commits[&commit];
        reply(
            200,
            &json!({"sha": commit, "author": {"login": author},
                    "commit": {"author": {"name": author}}}),
        )
    }

    fn pulls_of(&self, reference: &str, target: &Target) -> Response {
        let Some(commit) = self.resolve(reference) else {
            return failure(404, "No commit found for SHA");
        };
        let items = self
            .pulls
            .iter()
            .filter(|pull| {
                pull.head == commit
                    || pull
                        .merged
                        .as_ref()
                        .is_some_and(|(merged, _)| *merged == commit)
            })
            .map(pull_json)
            .collect();
        self.page(items, target)
    }

    fn list_reviews(&self, number: &str, target: &Target) -> Response {
        let Some(pull) = self.pull(number) else {
            return failure(404, "Not Found");
        };
        let items = pull
            .reviews
            .iter()
            .map(|review| {
                json!({"id": review.id, "user": {"login": review.reviewer},
                       "state": review.state, "commit_id": review.commit})
            })
            .collect();
        self.page(items, target)
    }

    fn pull(&self, number: &str) -> Option<&GitHubPullRequest> {
        let number: u64 = number.parse().ok()?;
        self.pulls.iter().find(|pull| pull.number == number)
    }

    fn create_pull_request(&mut self, body: &Value) -> Response {
        let (Some(title), Some(branch), Some(base)) = (
            body["title"].as_str(),
            body["head"].as_str(),
            body["base"].as_str(),
        ) else {
            return invalid("Validation Failed", "PullRequest", "title, head and base");
        };
        let (Some(head), Some(base_head)) = (self.branches.get(branch), self.branches.get(base))
        else {
            return invalid("Validation Failed", "PullRequest", "head or base");
        };
        if head == base_head {
            return failure(422, &format!("No commits between {base} and {branch}"));
        }
        if self
            .pulls
            .iter()
            .any(|pull| pull.branch == branch && pull.merged.is_none())
        {
            return failure(422, &format!("A pull request already exists for {branch}"));
        }
        let number = self.pulls.iter().map(|pull| pull.number).max().unwrap_or(0) + 1;
        let pull = GitHubPullRequest {
            number,
            author: self.login.clone(),
            title: title.to_owned(),
            body: body["body"].as_str().unwrap_or_default().to_owned(),
            base: base.to_owned(),
            branch: branch.to_owned(),
            head: head.clone(),
            merged: None,
            reviews: Vec::new(),
        };
        let shown = pull_json(&pull);
        self.pulls.push(pull);
        reply(201, &shown)
    }

    fn show_file(&self, path: &str, target: &Target) -> Response {
        let branch = target.query("ref").unwrap_or(&self.default_branch);
        match self.files.get(&(branch.to_owned(), path.to_owned())) {
            Some(file) => reply(
                200,
                &json!({"type": "file", "path": path, "sha": file.sha,
                        "encoding": "base64", "content": STANDARD.encode(&file.content)}),
            ),
            None => failure(404, "Not Found"),
        }
    }

    fn write_file(&mut self, path: &str, body: &Value) -> Response {
        let (Some(branch), Some(encoded), Some(_message)) = (
            body["branch"].as_str(),
            body["content"].as_str(),
            body["message"].as_str(),
        ) else {
            return invalid(
                "Validation Failed",
                "contents",
                "message, content and branch",
            );
        };
        if !self.branches.contains_key(branch) {
            return failure(404, "Branch not found");
        }
        let Some(content) = STANDARD
            .decode(encoded)
            .ok()
            .and_then(|bytes| String::from_utf8(bytes).ok())
        else {
            return invalid("Validation Failed", "contents", "content");
        };
        let key = (branch.to_owned(), path.to_owned());
        let existing = self.files.get(&key).map(|file| file.sha.clone());
        if existing.is_some() && body["sha"].as_str() != existing.as_deref() {
            return failure(409, &format!("{path} does not match the sha of the file"));
        }
        let commit = format!("{:040x}", self.take_id());
        self.commits.insert(commit.clone(), self.login.clone());
        self.branches.insert(branch.to_owned(), commit.clone());
        let sha = blob_sha(&content);
        self.files.insert(
            key,
            File {
                content,
                sha: sha.clone(),
            },
        );
        let status = if existing.is_some() { 200 } else { 201 };
        reply(
            status,
            &json!({"content": {"path": path, "sha": sha}, "commit": {"sha": commit}}),
        )
    }

    fn dispatch(&mut self, file: &str, body: &Value) -> Response {
        let Some(declared) = self.workflows.get(file) else {
            return failure(404, "Not Found");
        };
        let Some(branch) = body["ref"]
            .as_str()
            .filter(|name| self.branches.contains_key(*name))
        else {
            return failure(422, "No ref found for the dispatch");
        };
        let mut inputs = BTreeMap::new();
        if let Some(given) = body["inputs"].as_object() {
            for (name, value) in given {
                let Some(text) = value.as_str() else {
                    return failure(422, &format!("Input {name} must be a string"));
                };
                if !declared.contains(name) {
                    return failure(422, &format!("Unexpected inputs provided: [\"{name}\"]"));
                }
                inputs.insert(name.clone(), text.to_owned());
            }
        }
        self.dispatches.push(GitHubDispatch {
            workflow: file.to_owned(),
            branch: branch.to_owned(),
            inputs,
        });
        Response {
            status: 204,
            headers: Vec::new(),
            body: Vec::new(),
        }
    }

    fn list_comments(&self, number: &str, target: &Target) -> Response {
        let Some(pull) = self.pull(number) else {
            return failure(404, "Not Found");
        };
        let items = self
            .comments
            .iter()
            .filter(|comment| comment.pull_request == pull.number)
            .map(|comment| self.comment_json(comment))
            .collect();
        self.page(items, target)
    }

    fn create_comment(&mut self, number: &str, body: &Value) -> Response {
        let Some(pull) = self.pull(number).map(|pull| pull.number) else {
            return failure(404, "Not Found");
        };
        let Some(text) = body["body"].as_str() else {
            return invalid("Validation Failed", "IssueComment", "body");
        };
        let id = self.take_id();
        let comment = GitHubComment {
            id,
            pull_request: pull,
            body: text.to_owned(),
        };
        let shown = self.comment_json(&comment);
        self.comments.push(comment);
        reply(201, &shown)
    }

    fn edit_comment(&mut self, id: &str, body: &Value) -> Response {
        let Some(text) = body["body"].as_str() else {
            return invalid("Validation Failed", "IssueComment", "body");
        };
        let Some(index) = id
            .parse::<u64>()
            .ok()
            .and_then(|id| self.comments.iter().position(|comment| comment.id == id))
        else {
            return failure(404, "Not Found");
        };
        self.comments[index].body = text.to_owned();
        reply(200, &self.comment_json(&self.comments[index]))
    }

    fn comment_json(&self, comment: &GitHubComment) -> Value {
        json!({"id": comment.id, "body": comment.body, "user": {"login": self.login}})
    }

    /// Slices one page of `items` and returns the slice and optional `Link`
    /// header for the next page.
    pub(super) fn paginate(
        &self,
        items: Vec<Value>,
        target: &Target,
    ) -> (Vec<Value>, Option<String>) {
        let size = target
            .query("per_page")
            .and_then(|text| text.parse::<usize>().ok())
            .unwrap_or(30)
            .clamp(1, self.page_size);
        let number = target
            .query("page")
            .and_then(|text| text.parse::<usize>().ok())
            .unwrap_or(1)
            .max(1);
        let start = (number - 1) * size;
        let more = items.len() > start + size;
        let shown: Vec<Value> = items.into_iter().skip(start).take(size).collect();
        let next = more.then(|| format!("<{}>; rel=\"next\"", target.with_page(number + 1)));
        (shown, next)
    }

    /// One page of `items`, as `page` and `per_page` ask, with the `Link`
    /// header that names the next one.
    pub(super) fn page(&self, items: Vec<Value>, target: &Target) -> Response {
        let (shown, next) = self.paginate(items, target);
        let mut response = reply(200, &Value::Array(shown));
        if let Some(link) = next {
            response.headers.push(("link".to_owned(), link));
        }
        response
    }
}

/// A request's address, split into the parts the routes read.
pub(super) struct Target {
    origin: String,
    path: String,
    query: Vec<(String, String)>,
}

impl Target {
    fn of(request: &Request) -> Self {
        let after_scheme = request
            .url
            .split_once("://")
            .map_or(0, |(scheme, _)| scheme.len() + 3);
        let path_start = request.url[after_scheme..]
            .find('/')
            .map_or(request.url.len(), |at| after_scheme + at);
        let (path, query) = request.url[path_start..]
            .split_once('?')
            .unwrap_or((&request.url[path_start..], ""));
        Self {
            origin: request.url[..path_start].to_owned(),
            path: path.to_owned(),
            query: query
                .split('&')
                .filter(|pair| !pair.is_empty())
                .map(|pair| {
                    let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                    (percent_decode(name), percent_decode(value))
                })
                .collect(),
        }
    }

    fn segments(&self) -> Vec<String> {
        self.path
            .split('/')
            .filter(|part| !part.is_empty())
            .map(percent_decode)
            .collect()
    }

    fn query(&self, name: &str) -> Option<&str> {
        self.query
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }

    /// This address with its `page` set to `number`.
    fn with_page(&self, number: usize) -> String {
        let mut pairs: Vec<String> = self
            .query
            .iter()
            .filter(|(name, _)| name != "page")
            .map(|(name, value)| format!("{}={}", percent_encode(name), percent_encode(value)))
            .collect();
        pairs.push(format!("page={number}"));
        format!("{}{}?{}", self.origin, self.path, pairs.join("&"))
    }
}

/// A stand-in for a blob's hash: stable, forty hexadecimal digits.
fn blob_sha(content: &str) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in content.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}{hash:016x}{:08x}", hash >> 32)
}

fn pull_json(pull: &GitHubPullRequest) -> Value {
    json!({
        "number": pull.number,
        "state": if pull.merged.is_some() { "closed" } else { "open" },
        "title": pull.title,
        "body": pull.body,
        "user": {"login": pull.author},
        "head": {"sha": pull.head, "ref": pull.branch},
        "base": {"ref": pull.base},
        "merge_commit_sha": pull.merged.as_ref().map(|(commit, _)| commit),
        "merged_at": pull.merged.as_ref().map(|(_, at)| at.to_string()),
    })
}

pub(super) fn reply(status: u16, body: &Value) -> Response {
    Response {
        status,
        headers: vec![(
            "content-type".to_owned(),
            "application/json; charset=utf-8".to_owned(),
        )],
        body: body.to_string().into_bytes(),
    }
}

pub(super) fn failure(status: u16, message: &str) -> Response {
    reply(status, &json!({"message": message}))
}

fn invalid(message: &str, resource: &str, field: &str) -> Response {
    reply(
        422,
        &json!({"message": message,
                "errors": [{"resource": resource, "field": field, "code": "invalid"}]}),
    )
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn ask(service: &mut GitHub, method: Method, path: &str, body: &Value) -> Response {
        let request = Request {
            method,
            url: format!("https://api.github.test{path}"),
            headers: vec![("Authorization".to_owned(), "Bearer secret".to_owned())],
            body: body.to_string().into_bytes(),
        };
        service.answer(&request, Timestamp::from_unix(Duration::from_secs(60)))
    }

    fn json_of(response: &Response) -> Value {
        serde_json::from_slice(&response.body).expect("the service answers in JSON")
    }

    #[test]
    fn a_wrong_token_is_refused_with_401() {
        let mut service = GitHub::new("acme/shop", "secret");
        let request = Request {
            method: Method::Get,
            url: "https://api.github.test/repos/acme/shop".to_owned(),
            headers: vec![("Authorization".to_owned(), "Bearer other".to_owned())],
            body: Vec::new(),
        };
        let response = service.answer(&request, Timestamp::default());
        assert_eq!(response.status, 401);
    }

    #[test]
    fn a_long_list_is_paged_with_a_link_to_the_next_page() {
        let mut service = GitHub::new("acme/shop", "secret").with_page_size(2);
        service.commit("aaaa1111", "ann");
        service.branch("main", "aaaa1111");
        for _ in 0..3 {
            let created = ask(
                &mut service,
                Method::Post,
                "/repos/acme/shop/deployments",
                &json!({"ref": "main", "environment": "prod:hub"}),
            );
            assert_eq!(created.status, 201);
        }
        let first = ask(
            &mut service,
            Method::Get,
            "/repos/acme/shop/deployments?environment=prod%3Ahub&per_page=100",
            &Value::Null,
        );
        assert_eq!(json_of(&first).as_array().map(Vec::len), Some(2));
        assert_eq!(
            first.header("link"),
            Some(
                "<https://api.github.test/repos/acme/shop/deployments?environment=prod%3Ahub&per_page=100&page=2>; rel=\"next\""
            )
        );
    }

    #[test]
    fn a_success_makes_the_earlier_success_inactive_unless_told_not_to() {
        let mut service = GitHub::new("acme/shop", "secret");
        service.commit("aaaa1111", "ann");
        service.branch("main", "aaaa1111");
        let mut ids = Vec::new();
        for _ in 0..2 {
            let created = ask(
                &mut service,
                Method::Post,
                "/repos/acme/shop/deployments",
                &json!({"ref": "main", "environment": "prod:hub"}),
            );
            let id = json_of(&created)["id"].as_u64().expect("an id");
            ids.push(id);
            ask(
                &mut service,
                Method::Post,
                &format!("/repos/acme/shop/deployments/{id}/statuses"),
                &json!({"state": "success"}),
            );
        }
        let states: Vec<_> = service.deployments()[0]
            .statuses
            .iter()
            .map(|status| status.state.as_str())
            .collect();
        assert_eq!(states, ["success", "inactive"]);
        let kept: Vec<_> = service.deployments()[1]
            .statuses
            .iter()
            .map(|status| status.state.as_str())
            .collect();
        assert_eq!(kept, ["success"]);
    }
}
