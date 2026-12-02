//! A simulated service that answers from recorded request and response
//! pairs, and fails on a request that has no recording.

use serde_json::Value;
use urepo_sys::sim::{Service, World};
use urepo_sys::{Method, Request, Response, Timestamp};

use super::github::{API, PREFIX, TOKEN, world};

/// One recorded pair.
struct Recorded {
    method: String,
    path: String,
    query: Option<String>,
    body: Option<Value>,
    status: u16,
    headers: Vec<(String, String)>,
    answer: Option<Value>,
}

/// The recordings of one fixture file. A pair answers the first request
/// that matches it and has not been answered, so a request sent twice needs
/// two pairs.
pub(crate) struct Replay {
    recorded: Vec<Recorded>,
    used: Vec<bool>,
    requests: Vec<Request>,
    misses: Vec<String>,
}

impl Replay {
    /// Reads a fixture file. Its first key must be `provenance`.
    ///
    /// # Panics
    ///
    /// When the file does not have the shape of the format.
    pub(crate) fn parse(text: &str) -> Self {
        assert!(
            text.trim_start().starts_with("{\n  \"provenance\":"),
            "a fixture starts with its provenance"
        );
        let document: Value = serde_json::from_str(text).expect("a fixture is JSON");
        let recorded: Vec<Recorded> = document["exchanges"]
            .as_array()
            .expect("a fixture has exchanges")
            .iter()
            .map(|exchange| {
                let request = &exchange["request"];
                let response = &exchange["response"];
                Recorded {
                    method: request["method"].as_str().expect("a method").to_owned(),
                    path: request["path"].as_str().expect("a path").to_owned(),
                    query: request["query"].as_str().map(str::to_owned),
                    body: request.get("body").cloned(),
                    status: response["status"]
                        .as_u64()
                        .and_then(|status| u16::try_from(status).ok())
                        .expect("a status"),
                    headers: response["headers"]
                        .as_object()
                        .into_iter()
                        .flatten()
                        .map(|(name, value)| {
                            (
                                name.to_lowercase(),
                                value.as_str().expect("a header value").to_owned(),
                            )
                        })
                        .collect(),
                    answer: response.get("body").cloned(),
                }
            })
            .collect();
        Self {
            used: vec![false; recorded.len()],
            recorded,
            requests: Vec::new(),
            misses: Vec::new(),
        }
    }

    fn matches(
        recorded: &Recorded,
        method: Method,
        path: &str,
        query: Option<&str>,
        body: &Value,
    ) -> bool {
        recorded.method == method.as_str()
            && recorded.path == path
            && recorded.query.as_deref() == query
            && recorded.body.as_ref().unwrap_or(&Value::Null) == body
    }
}

impl Service for Replay {
    fn answer(&mut self, request: &Request, _at: Timestamp) -> Response {
        self.requests.push(request.clone());
        let credentials = format!("Bearer {TOKEN}");
        let authorized = request
            .headers
            .iter()
            .any(|(name, value)| name == "Authorization" && *value == credentials);
        let rest = request
            .url
            .strip_prefix(API)
            .expect("the client sends requests to the API address");
        let (path, query) = match rest.split_once('?') {
            Some((path, query)) => (path, Some(query)),
            None => (rest, None),
        };
        let body: Value = if request.body.is_empty() {
            Value::Null
        } else {
            serde_json::from_slice(&request.body).expect("the client sends JSON")
        };
        let found = (0..self.recorded.len()).find(|&index| {
            !self.used[index]
                && Self::matches(&self.recorded[index], request.method, path, query, &body)
        });
        let (Some(index), true) = (found, authorized) else {
            let why = if authorized {
                "no recording"
            } else {
                "no credentials"
            };
            self.misses.push(format!(
                "{why} for {} {rest} {body}",
                request.method.as_str()
            ));
            return Response {
                status: 501,
                headers: Vec::new(),
                body: br#"{"message":"no recording"}"#.to_vec(),
            };
        };
        self.used[index] = true;
        let recorded = &self.recorded[index];
        Response {
            status: recorded.status,
            headers: recorded.headers.clone(),
            body: recorded
                .answer
                .as_ref()
                .map(Value::to_string)
                .unwrap_or_default()
                .into_bytes(),
        }
    }
}

/// A world that serves the fixture at the API address.
pub(crate) fn replaying(fixture: &str) -> World {
    let mut world = world();
    world.serve(PREFIX, Replay::parse(fixture));
    world
}

/// Reads a fixture file of `tests/fixtures/github` at compile time.
macro_rules! fixture {
    ($name:literal) => {
        include_str!(concat!("../../fixtures/github/", $name, ".json"))
    };
}
pub(crate) use fixture;

/// Asserts that every request had a recording and every recording was used,
/// which keeps the fixtures from holding pairs that nothing needs.
pub(crate) fn assert_complete(world: &mut World) {
    let replay = world
        .service_mut::<Replay>(PREFIX)
        .expect("the world serves a replay");
    assert!(replay.misses.is_empty(), "unrecorded: {:#?}", replay.misses);
    let unused: Vec<String> = replay
        .recorded
        .iter()
        .zip(&replay.used)
        .filter(|(_, used)| !**used)
        .map(|(recorded, _)| format!("{} {}", recorded.method, recorded.path))
        .collect();
    assert!(
        unused.is_empty(),
        "recordings nothing asked for: {unused:?}"
    );
}

/// The requests the client sent, as method, path and query.
pub(crate) fn sent(world: &mut World) -> Vec<String> {
    let replay = world
        .service_mut::<Replay>(PREFIX)
        .expect("the world serves a replay");
    replay
        .requests
        .iter()
        .map(|request| {
            let rest = request.url.strip_prefix(API).expect("the API address");
            format!("{} {rest}", request.method.as_str())
        })
        .collect()
}

/// The first request the client sent.
pub(crate) fn first_request(world: &mut World) -> Request {
    world
        .service_mut::<Replay>(PREFIX)
        .expect("the world serves a replay")
        .requests
        .first()
        .expect("the client sent a request")
        .clone()
}

/// The error text of the first miss, for a test that expects one.
pub(crate) fn misses(world: &mut World) -> Vec<String> {
    world
        .service_mut::<Replay>(PREFIX)
        .expect("the world serves a replay")
        .misses
        .clone()
}

#[test]
fn every_fixture_says_it_was_not_recorded_from_the_real_system() {
    for text in [
        fixture!("branch_head"),
        fixture!("comment_created"),
        fixture!("comment_updated"),
        fixture!("create_deployment"),
        fixture!("deployment_records"),
        fixture!("deployment_records_empty"),
        fixture!("dispatch_release"),
        fixture!("failures"),
        fixture!("open_pull_request"),
        fixture!("open_pull_request_new_file"),
        fixture!("pull_request"),
        fixture!("pull_request_absent"),
        fixture!("team_member"),
    ] {
        Replay::parse(text);
        assert!(
            text.contains("Not yet recorded from the real system"),
            "a hand-written fixture says so at its top"
        );
    }
}
