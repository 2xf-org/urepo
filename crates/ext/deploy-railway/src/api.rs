//! The GraphQL API of Railway, as a project token of one environment sees
//! it.

use std::pin::pin;
use std::time::Duration;

use futures::future::{self, Either};
use serde_json::{Value, json};
use urepo_api::ExtensionError;
use urepo_sys::{Method, Request, Sys};

/// The address of the API when `RAILWAY_API_URL` is not set.
const PUBLIC_API: &str = "https://backboard.railway.com/graphql/v2";

/// How long one request may wait for its answer.
const REQUEST_TIME: Duration = Duration::from_secs(30);

/// The Railway project and environment that a project token belongs to.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Place {
    pub(crate) project: String,
    pub(crate) environment: String,
    /// The name of the Railway environment, for messages.
    pub(crate) name: String,
}

/// What Railway says about one service in one environment.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Instance {
    /// How long Railway waits for the health check, in seconds.
    pub(crate) healthcheck_timeout: Option<u64>,
    /// The image that the service is set to.
    pub(crate) image: Option<String>,
    /// The id and the status of its newest deploy.
    pub(crate) latest: Option<(String, String)>,
}

/// The API, with the project token of the environment of a deploy.
pub(crate) struct Api<'a> {
    sys: &'a dyn Sys,
    url: String,
    token: String,
    /// The urepo environment of the deploy, for the fixes.
    environment: String,
}

impl<'a> Api<'a> {
    /// The API with the token in `RAILWAY_TOKEN`, which the forge gives to
    /// the deploy jobs of `environment`.
    pub(crate) fn open(sys: &'a dyn Sys, environment: &str) -> Result<Self, ExtensionError> {
        let token = sys
            .variable("RAILWAY_TOKEN")
            .filter(|token| !token.is_empty())
            .ok_or_else(|| {
                ExtensionError::new(format!(
                    "RAILWAY_TOKEN is not set, so urepo cannot reach Railway for {environment}\n  fix: add the secret RAILWAY_TOKEN, a project token of the Railway environment, to the environment {environment} of the forge"
                ))
            })?;
        let url = sys
            .variable("RAILWAY_API_URL")
            .filter(|url| !url.is_empty())
            .unwrap_or_else(|| PUBLIC_API.to_owned());
        Ok(Self {
            sys,
            url,
            token,
            environment: environment.to_owned(),
        })
    }

    /// The Railway project and environment of the token.
    pub(crate) async fn place(&self) -> Result<Place, ExtensionError> {
        let data = self
            .ask(
                "query { projectToken { projectId environmentId environment { name } } }",
                json!({}),
            )
            .await?;
        let token = &data["projectToken"];
        match (token["projectId"].as_str(), token["environmentId"].as_str()) {
            (Some(project), Some(environment)) => Ok(Place {
                project: project.to_owned(),
                environment: environment.to_owned(),
                name: token["environment"]["name"]
                    .as_str()
                    .unwrap_or(environment)
                    .to_owned(),
            }),
            _ => Err(self.not_a_project_token()),
        }
    }

    /// The services of `project`, as `(id, name)`.
    pub(crate) async fn services(
        &self,
        project: &str,
    ) -> Result<Vec<(String, String)>, ExtensionError> {
        let data = self
            .ask(
                "query($p: String!) { project(id: $p) { services { edges { node { id name } } } } }",
                json!({ "p": project }),
            )
            .await?;
        let edges = data["project"]["services"]["edges"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        Ok(edges
            .iter()
            .filter_map(|edge| {
                let node = &edge["node"];
                Some((
                    node["id"].as_str()?.to_owned(),
                    node["name"].as_str()?.to_owned(),
                ))
            })
            .collect())
    }

    /// What Railway says about `service` in `environment`.
    pub(crate) async fn instance(
        &self,
        environment: &str,
        service: &str,
    ) -> Result<Instance, ExtensionError> {
        let data = self
            .ask(
                "query($e: String!, $s: String!) { serviceInstance(environmentId: $e, serviceId: $s) { healthcheckTimeout source { image } latestDeployment { id status } } }",
                json!({ "e": environment, "s": service }),
            )
            .await?;
        let instance = &data["serviceInstance"];
        let latest = &instance["latestDeployment"];
        Ok(Instance {
            healthcheck_timeout: instance["healthcheckTimeout"].as_u64(),
            image: instance["source"]["image"].as_str().map(str::to_owned),
            latest: latest["id"]
                .as_str()
                .zip(latest["status"].as_str())
                .map(|(id, status)| (id.to_owned(), status.to_owned())),
        })
    }

    /// Sets the source of `service` in `environment` to `image`, with
    /// `credentials` to pull it, and starts no deploy.
    pub(crate) async fn set_image(
        &self,
        environment: &str,
        service: &str,
        image: &str,
        credentials: Option<(String, String)>,
        message: &str,
    ) -> Result<(), ExtensionError> {
        let mut settings = json!({ "source": { "image": image } });
        if let Some((username, password)) = credentials {
            settings["deploy"] = json!({
                "registryCredentials": { "username": username, "password": password }
            });
        }
        let patch = json!({ "services": { service: settings } });
        self.ask(
            "mutation($e: String!, $p: EnvironmentConfig!, $m: String) { environmentPatchCommit(environmentId: $e, patch: $p, commitMessage: $m, skipDeploys: true) }",
            json!({ "e": environment, "p": patch, "m": message }),
        )
        .await?;
        Ok(())
    }

    /// Starts a deploy of `service` in `environment`, and answers with its
    /// id.
    pub(crate) async fn deploy(
        &self,
        environment: &str,
        service: &str,
    ) -> Result<String, ExtensionError> {
        let data = self
            .ask(
                "mutation($s: String!, $e: String!) { serviceInstanceDeployV2(serviceId: $s, environmentId: $e) }",
                json!({ "s": service, "e": environment }),
            )
            .await?;
        data["serviceInstanceDeployV2"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| self.refused("serviceInstanceDeployV2", "it answered with no deploy"))
    }

    /// The status of the deploy `id`, such as `DEPLOYING` or `SUCCESS`.
    pub(crate) async fn status(&self, id: &str) -> Result<String, ExtensionError> {
        let data = self
            .ask(
                "query($d: String!) { deployment(id: $d) { status } }",
                json!({ "d": id }),
            )
            .await?;
        data["deployment"]["status"]
            .as_str()
            .map(str::to_owned)
            .ok_or_else(|| self.refused("deployment", "it answered with no status"))
    }

    /// The last lines of the build log and the deploy log of the deploy
    /// `id`.
    pub(crate) async fn logs(&self, id: &str, lines: u32) -> Result<String, ExtensionError> {
        let data = self
            .ask(
                "query($d: String!, $n: Int) { buildLogs(deploymentId: $d, limit: $n) { message } deploymentLogs(deploymentId: $d, limit: $n) { message } }",
                json!({ "d": id, "n": lines }),
            )
            .await?;
        let mut text = String::new();
        for log in ["buildLogs", "deploymentLogs"] {
            for line in data[log].as_array().into_iter().flatten() {
                if let Some(message) = line["message"].as_str() {
                    text.push_str(message);
                    text.push('\n');
                }
            }
        }
        Ok(text.trim_end().to_owned())
    }

    /// Sends one GraphQL query, and answers with its `data`.
    async fn ask(&self, query: &str, variables: Value) -> Result<Value, ExtensionError> {
        let name = operation(query);
        let request = Request {
            method: Method::Post,
            url: self.url.clone(),
            headers: vec![
                ("Content-Type".to_owned(), "application/json".to_owned()),
                ("Project-Access-Token".to_owned(), self.token.clone()),
                ("User-Agent".to_owned(), "urepo".to_owned()),
            ],
            body: json!({ "query": query, "variables": variables })
                .to_string()
                .into_bytes(),
        };
        let response = match future::select(
            pin!(self.sys.http(request)),
            pin!(self.sys.sleep(REQUEST_TIME)),
        )
        .await
        {
            Either::Left((Ok(response), _)) => response,
            Either::Left((Err(error), _)) => {
                return Err(self.no_answer(&error.to_string()));
            }
            Either::Right(((), _)) => {
                return Err(
                    self.no_answer(&format!("no answer in {} seconds", REQUEST_TIME.as_secs()))
                );
            }
        };
        if matches!(response.status, 401 | 403) {
            return Err(self.not_a_project_token());
        }
        let body: Value = serde_json::from_slice(&response.body).unwrap_or(Value::Null);
        if let Some(message) = body["errors"][0]["message"].as_str() {
            if message.contains("Not Authorized") {
                return Err(self.not_a_project_token());
            }
            return Err(self.refused(name, message));
        }
        if !(200..300).contains(&response.status) || body["data"].is_null() {
            return Err(self.refused(name, &format!("status {}", response.status)));
        }
        Ok(body["data"].clone())
    }

    fn no_answer(&self, why: &str) -> ExtensionError {
        ExtensionError::new(format!(
            "Railway does not answer at {}: {why}\n  fix: check https://status.railway.com, then deploy again",
            self.url
        ))
    }

    fn refused(&self, name: &str, why: &str) -> ExtensionError {
        ExtensionError::new(format!(
            "Railway refused {name}: {why}\n  fix: check that RAILWAY_TOKEN of the environment {} of the forge is a project token of its Railway environment, then deploy again",
            self.environment
        ))
    }

    fn not_a_project_token(&self) -> ExtensionError {
        ExtensionError::new(format!(
            "Railway does not take RAILWAY_TOKEN of the environment {} as a project token\n  fix: make a project token in the Railway environment, and set it as the secret RAILWAY_TOKEN of the environment {} of the forge",
            self.environment, self.environment
        ))
    }
}

/// The first field that `query` asks for, such as `projectToken`.
fn operation(query: &str) -> &str {
    query
        .split_once('{')
        .map_or(query, |(_, rest)| rest)
        .trim_start()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .next()
        .unwrap_or(query)
}
