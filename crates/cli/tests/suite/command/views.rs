//! `urepo` with no arguments and `urepo ui`: the views over the same JSON that
//! `--json` prints.

use std::io::{BufRead as _, BufReader, Read as _, Write as _};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Stdio};

use serde_json::Value;

use crate::support::workspace::{Workspace, running_workspace};

/// A running `urepo ui`, ended when dropped.
struct Ui {
    child: Child,
    port: u16,
}

impl Ui {
    /// Starts `urepo ui` with `arguments` and waits for it to say where it
    /// listens.
    fn start(workspace: &Workspace, arguments: &[&str]) -> Self {
        let mut command = workspace.command(Path::new("."), &[&["ui"], arguments].concat());
        let mut child = command
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("urepo ui starts");
        let mut line = String::new();
        let stdout = child.stdout.take().expect("standard output is piped");
        BufReader::new(stdout)
            .read_line(&mut line)
            .expect("urepo ui prints a line");
        let Some(address) = line.split("http://127.0.0.1:").nth(1) else {
            let mut stderr = String::new();
            let _ = child
                .stderr
                .take()
                .expect("piped")
                .read_to_string(&mut stderr);
            panic!("urepo ui did not listen: {line:?} {stderr}");
        };
        let port = address
            .split('/')
            .next()
            .and_then(|port| port.parse().ok())
            .expect("the line names a port");
        Self { child, port }
    }

    /// Sends a request and returns the status and the body.
    fn request(&self, method: &str, path: &str) -> (u16, String) {
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).expect("urepo ui accepts");
        write!(
            stream,
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nConnection: close\r\n\r\n",
            self.port
        )
        .expect("the request is written");
        let mut answer = String::new();
        stream
            .read_to_string(&mut answer)
            .expect("the answer is text");
        let (head, body) = answer.split_once("\r\n\r\n").expect("an answer has a head");
        let status = head
            .split(' ')
            .nth(1)
            .and_then(|status| status.parse().ok())
            .expect("a status line");
        (status, body.to_owned())
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

#[test]
fn urepo_with_no_arguments_and_no_terminal_prints_the_help_and_exits_2() {
    let workspace = running_workspace();
    let run = workspace.urepo(&[]);
    assert_eq!(run.status, 2);
    assert!(run.stderr.contains("Usage: urepo"), "{}", run.stderr);
    assert!(run.stderr.contains("ui "), "{}", run.stderr);
    assert_eq!(run.stdout, "");
}

#[test]
fn with_json_and_no_command_the_refusal_is_a_failure_document() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["--json"]);
    assert_eq!(run.status, 2);
    let document: Value = serde_json::from_str(&run.stdout).expect("one JSON document");
    assert_eq!(document["v"], 1);
    assert!(document["error"].as_str().unwrap().contains("Usage: urepo"));
}

#[test]
fn urepo_ui_serves_the_page_and_the_document_over_the_loopback_address() {
    let workspace = running_workspace();
    let ui = Ui::start(&workspace, &[]);
    let (status, page) = ui.request("GET", "/");
    assert_eq!(status, 200);
    assert!(page.starts_with("<!doctype html>"));
    for title in [
        "<h2>tasks</h2>",
        "<h2>output</h2>",
        "<h2>release status</h2>",
    ] {
        assert!(page.contains(title), "{title}");
    }
    let (status, body) = ui.request("GET", "/document.json");
    assert_eq!(status, 200);
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");
    assert_eq!(document["v"], 1);
    assert_eq!(document["run"]["state"], "idle");
}

#[test]
fn the_document_has_the_fields_of_urepo_json_task_list_and_the_reason_of_urepo_json_release_status()
{
    let workspace = running_workspace();
    let listed = workspace.urepo(&["--json", "task", "list"]);
    assert_eq!(listed.status, 0, "{}", listed.stderr);
    let listed: Value = serde_json::from_str(&listed.stdout).expect("task list prints JSON");
    let status = workspace.urepo(&["--json", "release", "status"]);
    let status: Value = serde_json::from_str(&status.stdout).expect("a failure is JSON too");

    let ui = Ui::start(&workspace, &[]);
    let (_, body) = ui.request("GET", "/document.json");
    let document: Value = serde_json::from_str(&body).expect("the document is JSON");

    let shown = document["tasks"].as_array().expect("tasks");
    let expected = listed["tasks"].as_array().expect("tasks");
    assert_eq!(shown.len(), expected.len());
    assert!(!shown.is_empty());
    for (row, entry) in shown.iter().zip(expected) {
        for (field, value) in entry.as_object().expect("an entry is an object") {
            assert_eq!(&row[field], value, "{field}");
        }
    }
    // Release status needs an environment and GitHub here, which this
    // workspace lacks, so the pane carries the reason the command gives.
    let mut released = document["release"].clone();
    for _ in 0..50 {
        if released["state"] != "loading" {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
        let (_, body) = ui.request("GET", "/document.json");
        released = serde_json::from_str::<Value>(&body).expect("JSON")["release"].clone();
    }
    assert_eq!(released["state"], "unavailable");
    assert_eq!(released["reason"], status["error"]);
}

#[test]
fn urepo_ui_is_read_only() {
    let workspace = running_workspace();
    let ui = Ui::start(&workspace, &[]);
    for method in ["POST", "PUT", "PATCH", "DELETE", "HEAD"] {
        for path in ["/", "/document.json", "/run"] {
            assert_eq!(ui.request(method, path).0, 405, "{method} {path}");
        }
    }
    assert_eq!(ui.request("GET", "/nothing").0, 404);
    assert_eq!(workspace.ran(), Vec::<String>::new());
}

#[test]
fn urepo_ui_listens_on_the_port_it_is_given() {
    let workspace = running_workspace();
    let free = {
        let socket = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
        socket.local_addr().expect("an address").port()
    };
    let ui = Ui::start(&workspace, &["--port", &free.to_string()]);
    assert_eq!(ui.port, free);
}

#[test]
fn urepo_ui_cannot_be_told_to_listen_beyond_this_machine() {
    let workspace = running_workspace();
    let run = workspace.urepo(&["ui", "--host", "0.0.0.0"]);
    assert_eq!(run.status, 2);
    assert!(run.stderr.contains("--host"), "{}", run.stderr);
}

#[test]
fn a_port_in_use_ends_urepo_ui_with_status_4() {
    let workspace = running_workspace();
    let taken = std::net::TcpListener::bind(("127.0.0.1", 0)).expect("a free port");
    let port = taken.local_addr().expect("an address").port();
    let run = workspace.urepo(&["ui", "--port", &port.to_string()]);
    assert_eq!(run.status, 4, "{}", run.stderr);
    assert!(run.stderr.contains("cannot listen"), "{}", run.stderr);
}
