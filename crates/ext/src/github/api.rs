//! One call to GitHub's REST API: the request, its pages, timeout, and the
//! error a failure becomes.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::time::Duration;

use futures::future::{self, Either};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use urepo_core::check::Unanswered;
use urepo_core::release::ReleaseError;
use urepo_sys::{Method, Request, Response, Sys};

use crate::github::settings::Settings;

/// The version of the REST API that urepo is written against.
const API_VERSION: &str = "2022-11-28";

/// How long one GitHub API call may wait for its response.
const TIMEOUT: Duration = Duration::from_secs(60);

/// Maximum pages followed across `Link: rel="next"` headers before aborting.
const MAX_PAGES: usize = 200;

/// A request to an endpoint of the repository or of its organization.
pub(crate) struct Call {
    method: Method,
    path: String,
    query: Vec<(&'static str, String)>,
    body: Option<Value>,
    permission: &'static str,
    tolerated: Option<u16>,
}

impl Call {
    /// A request of `method` to `path`, such as `/repos/o/r/deployments`.
    /// `permission` names what the token needs for it, such as
    /// `deployments: write`, for the error of a 403.
    pub(crate) fn new(method: Method, path: String, permission: &'static str) -> Self {
        Self {
            method,
            path,
            query: Vec::new(),
            body: None,
            permission,
            tolerated: None,
        }
    }

    /// Adds a query parameter.
    pub(crate) fn query(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.query.push((name, value.into()));
        self
    }

    /// Sets the JSON body.
    pub(crate) fn body(mut self, body: Value) -> Self {
        self.body = Some(body);
        self
    }

    /// Returns a response with `status` to the caller instead of an error.
    pub(crate) const fn tolerating(mut self, status: u16) -> Self {
        self.tolerated = Some(status);
        self
    }
}

/// Internal GitHub API failure before translation into either [`ReleaseError`]
/// (for release and CI operations) or [`Unanswered`] (for read-only condition checks).
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum ApiError {
    /// 401 unauthorized.
    Unauthorized { endpoint: String },
    /// 403 with `x-ratelimit-remaining: 0`.
    RateLimited { endpoint: String },
    /// 403 permission denied.
    Forbidden {
        endpoint: String,
        permission: &'static str,
        message: String,
    },
    /// Any other HTTP error status.
    Http {
        endpoint: String,
        status: u16,
        permission: &'static str,
        message: String,
    },
    /// Transport error, timeout, malformed JSON, or invalid pagination link.
    Other { endpoint: String, reason: String },
}

impl ApiError {
    fn status(&self) -> Option<u16> {
        match self {
            Self::Unauthorized { .. } => Some(401),
            Self::RateLimited { .. } | Self::Forbidden { .. } => Some(403),
            Self::Http { status, .. } => Some(*status),
            Self::Other { .. } => None,
        }
    }

    fn reason(&self) -> String {
        match self {
            Self::Unauthorized { endpoint } => format!(
                "{endpoint} returned 401: GitHub rejected the token; check GITHUB_TOKEN or GH_TOKEN"
            ),
            Self::RateLimited { endpoint } => format!(
                "{endpoint} returned 403: the rate limit of the token is used up; wait for it to reset"
            ),
            Self::Forbidden {
                endpoint,
                permission,
                message,
            } => format!(
                "{endpoint} returned 403: the token lacks the permission `{permission}`; grant it to the \
                 token ({message})"
            ),
            Self::Http {
                endpoint,
                status: 404,
                permission,
                message,
            } => format!(
                "{endpoint} returned 404: the repository or the object does not exist, or the token cannot \
                 see it, which needs the permission `{permission}` ({message})"
            ),
            Self::Http {
                endpoint,
                status: 422,
                message,
                ..
            } => format!("{endpoint} returned 422: GitHub refused the request ({message})"),
            Self::Http {
                endpoint,
                status,
                message,
                ..
            } => format!("{endpoint} returned {status} ({message})"),
            Self::Other { endpoint, reason } => format!("{endpoint} {reason}"),
        }
    }
}

impl From<ApiError> for ReleaseError {
    fn from(error: ApiError) -> Self {
        Self::GitHub {
            reason: error.reason(),
            status: error.status(),
        }
    }
}

impl From<ApiError> for Unanswered {
    fn from(error: ApiError) -> Self {
        match error {
            ApiError::Forbidden { permission, .. } => Self::Denied {
                needs: permission.to_owned(),
            },
            ApiError::Unauthorized { .. } => Self::Failed {
                reason: "GitHub rejected the token; check GITHUB_TOKEN or GH_TOKEN".to_owned(),
            },
            other => Self::Failed {
                reason: other.reason(),
            },
        }
    }
}

/// GitHub's API as one repository's token sees it.
pub(crate) struct Api<'call> {
    sys: &'call dyn Sys,
    settings: Settings,
}

#[derive(Deserialize)]
struct Failure {
    message: Option<String>,
    errors: Option<Vec<Value>>,
}

impl<'call> Api<'call> {
    pub(crate) fn new(sys: &'call dyn Sys, settings: Settings) -> Self {
        Self { sys, settings }
    }

    /// `/repos/{owner}/{name}` and `rest`.
    pub(crate) fn repository(&self, rest: &str) -> String {
        format!("/repos/{}{rest}", self.settings.repository)
    }

    /// The login of the account or organization that owns the repository.
    pub(crate) fn owner(&self) -> &str {
        self.settings
            .repository
            .split_once('/')
            .map_or(&self.settings.repository, |(owner, _)| owner)
    }

    /// Sends the call and returns its response, which is a success or the
    /// status the call tolerates.
    pub(crate) async fn send(&self, call: &Call) -> Result<Response, ApiError> {
        self.exchange(call, &self.address(call)).await
    }

    /// Sends the call and reads its JSON response.
    pub(crate) async fn json<T: DeserializeOwned>(&self, call: &Call) -> Result<T, ApiError> {
        let response = self.send(call).await?;
        self.decode(call, &response)
    }

    /// Sends a request for a list and every request for the next page, and
    /// returns all the items in the order GitHub gave them.
    pub(crate) async fn pages<T: DeserializeOwned>(&self, call: &Call) -> Result<Vec<T>, ApiError> {
        self.collect(call, None).await
    }

    /// [`Api::pages`] for an endpoint that wraps each page's list in an
    /// object, as `{"total_count": 2, "environments": [...]}` does, with the
    /// list under `field`.
    pub(crate) async fn pages_under<T: DeserializeOwned>(
        &self,
        call: &Call,
        field: &str,
    ) -> Result<Vec<T>, ApiError> {
        self.collect(call, Some(field)).await
    }

    async fn collect<T: DeserializeOwned>(
        &self,
        call: &Call,
        field: Option<&str>,
    ) -> Result<Vec<T>, ApiError> {
        let mut pages = self.paged(call, field);
        let mut items = Vec::new();
        while let Some(page) = pages.next().await? {
            items.extend(page);
        }
        Ok(items)
    }

    /// The pages of a list one at a time, for a caller that may stop before
    /// the last; `field` as [`Api::pages_under`] takes it.
    pub(crate) fn paged<'pages>(
        &'pages self,
        call: &'pages Call,
        field: Option<&'pages str>,
    ) -> Pages<'pages, 'call> {
        let address = self.address(call);
        Pages {
            api: self,
            call,
            field,
            visited: BTreeSet::from([address.clone()]),
            next: Some(address),
        }
    }

    fn address(&self, call: &Call) -> String {
        let mut address = format!("{}{}", self.settings.api, call.path);
        for (index, (name, value)) in call.query.iter().enumerate() {
            address.push(if index == 0 { '?' } else { '&' });
            let _ = write!(address, "{name}={}", urepo_sys::percent_encode(value));
        }
        address
    }

    async fn exchange(&self, call: &Call, address: &str) -> Result<Response, ApiError> {
        let mut headers = vec![
            ("Authorization".to_owned(), self.settings.token.bearer()),
            (
                "Accept".to_owned(),
                "application/vnd.github+json".to_owned(),
            ),
            ("X-GitHub-Api-Version".to_owned(), API_VERSION.to_owned()),
            ("User-Agent".to_owned(), "urepo".to_owned()),
        ];
        let body = call.body.as_ref().map(Value::to_string).unwrap_or_default();
        if call.body.is_some() {
            headers.push(("Content-Type".to_owned(), "application/json".to_owned()));
        }
        let request = Request {
            method: call.method,
            url: address.to_owned(),
            headers,
            body: body.into_bytes(),
        };
        let exchange = self.sys.http(request);
        let timeout = self.sys.sleep(TIMEOUT);
        let response = match future::select(exchange, timeout).await {
            Either::Left((Ok(response), _)) => response,
            Either::Left((Err(error), _)) => {
                return Err(self.refusal(call, &format!("got no response ({error})")));
            }
            Either::Right(_) => return Err(self.refusal(call, "did not answer in time")),
        };
        if response.status < 300 || call.tolerated == Some(response.status) {
            return Ok(response);
        }
        Err(self.failed(call, &response))
    }

    /// Reads the JSON of a response that `call` got.
    pub(crate) fn decode<T: DeserializeOwned>(
        &self,
        call: &Call,
        response: &Response,
    ) -> Result<T, ApiError> {
        serde_json::from_slice(&response.body).map_err(|error| {
            self.refusal(
                call,
                &format!("answered with a body that is not the documented JSON ({error})"),
            )
        })
    }

    /// The name of the endpoint in an error: the method and the path, which
    /// carry no credential.
    fn endpoint(&self, call: &Call) -> String {
        format!("{} {}", call.method.as_str(), call.path)
    }

    fn refusal(&self, call: &Call, reason: &str) -> ApiError {
        ApiError::Other {
            endpoint: self.endpoint(call),
            reason: reason.to_owned(),
        }
    }

    /// Classifies a failure response from GitHub.
    fn failed(&self, call: &Call, response: &Response) -> ApiError {
        let detail: Failure = serde_json::from_slice(&response.body).unwrap_or(Failure {
            message: None,
            errors: None,
        });
        let mut message = detail.message.unwrap_or_default();
        for error in detail.errors.iter().flatten() {
            let _ = write!(message, "; {error}");
        }
        let message: String = message.chars().take(300).collect();
        let endpoint = self.endpoint(call);
        let permission = call.permission;
        let rate_limited = response.header("x-ratelimit-remaining") == Some("0");
        match response.status {
            401 => ApiError::Unauthorized { endpoint },
            403 if rate_limited => ApiError::RateLimited { endpoint },
            403 => ApiError::Forbidden {
                endpoint,
                permission,
                message,
            },
            status => ApiError::Http {
                endpoint,
                status,
                permission,
                message,
            },
        }
    }
}

/// The pages of one list, which follow `Link: rel="next"` headers.
pub(crate) struct Pages<'pages, 'call> {
    api: &'pages Api<'call>,
    call: &'pages Call,
    field: Option<&'pages str>,
    visited: BTreeSet<String>,
    next: Option<String>,
}

impl Pages<'_, '_> {
    /// The items of the next page in the order GitHub gave them, or `None`
    /// after the last page.
    pub(crate) async fn next<T: DeserializeOwned>(&mut self) -> Result<Option<Vec<T>>, ApiError> {
        let Some(address) = self.next.take() else {
            return Ok(None);
        };
        let (api, call) = (self.api, self.call);
        let response = api.exchange(call, &address).await?;
        let items = match self.field {
            None => api.decode::<Vec<T>>(call, &response)?,
            Some(field) => {
                let mut page: Value = api.decode(call, &response)?;
                let list = page.get_mut(field).map(Value::take).ok_or_else(|| {
                    api.refusal(call, &format!("answered without the list `{field}`"))
                })?;
                serde_json::from_value(list).map_err(|error| {
                    api.refusal(
                        call,
                        &format!(
                            "answered with `{field}` that is not the documented JSON ({error})"
                        ),
                    )
                })?
            }
        };
        if let Some(next) = response.header("link").and_then(next_page) {
            if !within_api(&api.settings.api, &next) {
                return Err(api.refusal(call, "announced a next page outside the API"));
            }
            if next == address {
                return Err(api.refusal(call, "announced the page it just returned as the next"));
            }
            if !self.visited.insert(next.clone()) {
                return Err(api.refusal(call, "announced a page it already returned as the next"));
            }
            if self.visited.len() > MAX_PAGES {
                return Err(api.refusal(call, "exceeded the page limit"));
            }
            self.next = Some(next);
        }
        Ok(Some(items))
    }
}

/// Whether `next` stays within the configured API base URL on a path or query
/// boundary, so a prefix-spoofed host such as `https://api.github.com.evil/...`
/// never receives the bearer token.
fn within_api(api: &str, next: &str) -> bool {
    next.strip_prefix(api)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with('/') || rest.starts_with('?'))
}

/// The address that a `Link` header announces as the next page.
fn next_page(link: &str) -> Option<String> {
    link.split(',').find_map(|part| {
        let (address, parameters) = part.split_once(';')?;
        let is_next = parameters
            .split(';')
            .any(|parameter| parameter.trim().replace(' ', "") == "rel=\"next\"");
        let address = address.trim().strip_prefix('<')?.strip_suffix('>')?;
        is_next.then(|| address.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_next_page_is_the_link_with_rel_next() {
        let link = "<https://api.github.test/x?page=1>; rel=\"prev\", \
                    <https://api.github.test/x?page=3>; rel=\"next\", \
                    <https://api.github.test/x?page=9>; rel=\"last\"";
        assert_eq!(
            next_page(link).as_deref(),
            Some("https://api.github.test/x?page=3")
        );
        assert_eq!(next_page("<https://a.test/x?page=1>; rel=\"prev\""), None);
    }

    #[test]
    fn within_api_requires_a_path_or_query_boundary() {
        let api = "https://api.github.com";
        assert!(within_api(api, "https://api.github.com/repos/a/b?page=2"));
        assert!(within_api(api, "https://api.github.com?page=2"));
        assert!(!within_api(
            api,
            "https://api.github.com.evil.test/repos/a/b"
        ));
        assert!(!within_api(api, "https://api.github.com:8443/repos/a/b"));
        assert!(!within_api(api, "https://elsewhere.test/steal"));
    }

    #[test]
    fn rate_limit_403_is_a_failure_and_permission_403_is_a_denial() {
        let denied = Unanswered::from(ApiError::Forbidden {
            endpoint: "GET /x".to_owned(),
            permission: "contents: read",
            message: "forbidden".to_owned(),
        });
        assert_eq!(
            denied,
            Unanswered::Denied {
                needs: "contents: read".to_owned()
            }
        );

        let limited = Unanswered::from(ApiError::RateLimited {
            endpoint: "GET /x".to_owned(),
        });
        assert!(
            matches!(&limited, Unanswered::Failed { reason } if reason.contains("rate limit")),
            "{limited:?}"
        );

        let unauth = Unanswered::from(ApiError::Unauthorized {
            endpoint: "GET /x".to_owned(),
        });
        assert!(
            matches!(&unauth, Unanswered::Failed { reason } if reason.contains("GITHUB_TOKEN")),
            "{unauth:?}"
        );
    }
}
