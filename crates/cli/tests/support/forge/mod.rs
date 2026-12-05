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

/// What the simulated GitHub holds, for each side, and the faults that it
/// plays.
#[derive(Default)]
struct State {
    check: check::Held,
    deploy: deploy::Held,
    faults: Vec<Fault>,
}

/// A fault of the calls whose path holds `part`: a slow answer, or an
/// answer with a status that is not a success, `times` times, or for good
/// when `times` is `None`.
struct Fault {
    part: String,
    kind: Kind,
    times: Option<usize>,
}

/// What a fault does to a call.
#[derive(Clone, Copy)]
enum Kind {
    /// The answer comes after this long.
    Slow(std::time::Duration),
    /// The answer is this status, such as 502, or 410 for an artifact that
    /// expired.
    Status(u16),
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

    /// Answers the next `times` calls whose path holds `part` with `status`,
    /// such as 502 for a GitHub that fails.
    pub(crate) fn fail_next(&self, part: &str, status: u16, times: usize) {
        self.fault(part, Kind::Status(status), Some(times));
    }

    /// Answers each call whose path holds `part` after `delay`.
    pub(crate) fn slow(&self, part: &str, delay: std::time::Duration) {
        self.fault(part, Kind::Slow(delay), None);
    }

    /// Answers each download of an artifact with 410, as GitHub does when
    /// the artifact expired.
    pub(crate) fn expire_artifacts(&self) {
        self.fault("/zip", Kind::Status(410), None);
    }

    fn fault(&self, part: &str, kind: Kind, times: Option<usize>) {
        self.state().faults.push(Fault {
            part: part.to_owned(),
            kind,
            times,
        });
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
    let fault = {
        let mut state = state
            .lock()
            .expect("the simulated GitHub never panics while it holds its state");
        played(&mut state.faults, &target)
    };
    if let Some(Kind::Slow(delay)) = fault {
        thread::sleep(delay);
    }
    let (status, answer, kind) = match fault {
        Some(Kind::Status(status)) => (
            status,
            br#"{"message": "the simulated GitHub fails this call"}"#.to_vec(),
            "application/json",
        ),
        _ => {
            let mut state = state
                .lock()
                .expect("the simulated GitHub never panics while it holds its state");
            answer(&mut state, &method, &target, &body, base)
        }
    };
    let mut stream = stream;
    let head = format!(
        "HTTP/1.1 {status} OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        answer.len()
    );
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(&answer);
}

/// The fault that the call to `target` plays, if one matches, counted.
fn played(faults: &mut Vec<Fault>, target: &str) -> Option<Kind> {
    let place = faults
        .iter()
        .position(|fault| target.contains(&fault.part))?;
    let kind = faults[place].kind;
    if let Some(times) = &mut faults[place].times {
        *times -= 1;
        if *times == 0 {
            faults.remove(place);
        }
    }
    Some(kind)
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
