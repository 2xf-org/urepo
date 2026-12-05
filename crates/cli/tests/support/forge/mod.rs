//! A simulated GitHub on a local port: it keeps the marks of each check
//! run, deployments of any state and payload, requests, and the branch
//! rules of each environment, and answers the REST calls of
//! `urepo-forge-github`. The calls of each side live in the file of its
//! track: [`check`] and [`deploy`].

mod check;
mod deploy;

pub(crate) use deploy::RUN;

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::thread;

use serde_json::Value;

/// The repository that the simulated GitHub holds.
pub(crate) const REPOSITORY: &str = "acme/acme";

/// The status, the body, and the content type of the answer to one call.
type Answer = (u16, Vec<u8>, &'static str);

/// What the simulated GitHub holds, for each side.
#[derive(Default)]
struct State {
    check: check::Held,
    deploy: deploy::Held,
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

/// The answer to one call.
fn answer(state: &mut State, method: &str, target: &str, body: &Value, base: &str) -> Answer {
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    let query: BTreeMap<&str, &str> = query
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .collect();
    let repository = format!("/repos/{REPOSITORY}");
    let Some(rest) = path.strip_prefix(&repository) else {
        return check::answer_outside(&state.check, path).unwrap_or_else(not_found);
    };
    let segments: Vec<&str> = rest.trim_start_matches('/').split('/').collect();
    check::answer(&state.check, method, &segments, &query, base)
        .or_else(|| deploy::answer(&mut state.deploy, method, &segments, &query, body))
        .unwrap_or_else(not_found)
}

fn ok(value: &Value) -> Answer {
    (
        200,
        serde_json::to_vec(value).unwrap_or_default(),
        "application/json",
    )
}

fn not_found() -> Answer {
    (
        404,
        br#"{"message": "Not Found"}"#.to_vec(),
        "application/json",
    )
}
