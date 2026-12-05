//! One call to the REST API of GitHub.

use std::pin::pin;
use std::time::Duration;

use futures::future::{self, Either};
use serde::de::DeserializeOwned;
use serde_json::Value;
use urepo_api::ExtensionError;
use urepo_sys::{Method, Request, Response, Sys};

use crate::settings::Settings;

/// The version of the REST API that urepo is written against.
const API_VERSION: &str = "2022-11-28";

/// How long one call may wait for its response.
const TIMEOUT: Duration = Duration::from_secs(60);

/// The API of GitHub, as the token of one repository sees it.
pub(crate) struct Api<'api> {
    sys: &'api dyn Sys,
    settings: &'api Settings,
}

impl<'api> Api<'api> {
    /// The API with `settings`.
    pub(crate) const fn new(sys: &'api dyn Sys, settings: &'api Settings) -> Self {
        Self { sys, settings }
    }

    /// The path of `rest` in the repository, such as
    /// `/repos/acme/acme/deployments`.
    pub(crate) fn repository(&self, rest: &str) -> String {
        format!("/repos/{}{rest}", self.settings.repository)
    }

    /// Sends a request to `target`, a path of the API or a whole address,
    /// and returns the response when its status is a success.
    ///
    /// # Errors
    ///
    /// When no response arrives in time, and when GitHub answers with a
    /// failure.
    pub(crate) async fn send(
        &self,
        method: Method,
        target: &str,
        body: Option<&Value>,
    ) -> Result<Response, ExtensionError> {
        let url = if target.starts_with('/') {
            format!("{}{target}", self.settings.api)
        } else {
            target.to_owned()
        };
        let mut headers = vec![
            (
                "Accept".to_owned(),
                "application/vnd.github+json".to_owned(),
            ),
            ("Authorization".to_owned(), self.settings.token.bearer()),
            ("X-GitHub-Api-Version".to_owned(), API_VERSION.to_owned()),
            ("User-Agent".to_owned(), "urepo".to_owned()),
        ];
        let body = match body {
            Some(body) => {
                headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
                serde_json::to_vec(body).expect("a JSON value is JSON")
            }
            None => Vec::new(),
        };
        let request = Request {
            method,
            url,
            headers,
            body,
        };
        let shown = format!(
            "{} {}",
            method.as_str(),
            target.split('?').next().unwrap_or(target)
        );
        let response =
            match future::select(pin!(self.sys.http(request)), pin!(self.sys.sleep(TIMEOUT))).await
            {
                Either::Left((response, _)) => response.map_err(|error| {
                    ExtensionError::new(format!(
                        "GitHub did not answer {shown}: {error}\n  fix: check the network, and run the command again"
                    ))
                })?,
                Either::Right(((), _)) => {
                    return Err(ExtensionError::new(format!(
                        "GitHub did not answer {shown} in {} seconds\n  fix: try again, and see https://www.githubstatus.com when it fails again",
                        TIMEOUT.as_secs()
                    )));
                }
            };
        if (200..300).contains(&response.status) {
            return Ok(response);
        }
        Err(refusal(&shown, &response))
    }

    /// Sends a `GET` to `target`, and reads the JSON of the response.
    ///
    /// # Errors
    ///
    /// As [`send`](Self::send), and when the response is not the JSON that
    /// urepo expects.
    pub(crate) async fn get<T: DeserializeOwned>(&self, target: &str) -> Result<T, ExtensionError> {
        let response = self.send(Method::Get, target, None).await?;
        read(target, &response)
    }

    /// Sends a `POST` of `body` to `target`, and reads the JSON of the
    /// response.
    ///
    /// # Errors
    ///
    /// As [`get`](Self::get).
    pub(crate) async fn post<T: DeserializeOwned>(
        &self,
        target: &str,
        body: &Value,
    ) -> Result<T, ExtensionError> {
        let response = self.send(Method::Post, target, Some(body)).await?;
        read(target, &response)
    }
}

/// The JSON of `response`.
fn read<T: DeserializeOwned>(target: &str, response: &Response) -> Result<T, ExtensionError> {
    serde_json::from_slice(&response.body).map_err(|error| {
        let target = target.split('?').next().unwrap_or(target);
        ExtensionError::new(format!(
            "GitHub answered {target} with JSON that urepo cannot read: {error}\n  fix: set GITHUB_API_URL to the API of GitHub, or unset it"
        ))
    })
}

/// The error of a response whose status is a failure.
fn refusal(shown: &str, response: &Response) -> ExtensionError {
    let message = serde_json::from_slice::<Value>(&response.body)
        .ok()
        .and_then(|body| {
            body.get("message")
                .and_then(Value::as_str)
                .map(str::to_owned)
        })
        .unwrap_or_default();
    let fix = match response.status {
        401 => "gh auth login, or set GITHUB_TOKEN to a token that works",
        403 | 404 => "give the token the repo scope, or the permission that this call needs",
        500.. => "try again, and see https://www.githubstatus.com when it fails again",
        _ => "report it with the command that you ran",
    };
    ExtensionError::new(format!(
        "GitHub refused {shown} with status {}: {message}\n  fix: {fix}",
        response.status
    ))
}
