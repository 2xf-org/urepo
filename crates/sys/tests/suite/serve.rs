//! Listening for requests: the real listener with a plain TCP client, and the
//! simulated one through the simulated network.
#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "these tests reach the real listener with a plain client"
)]

use std::io::{Read, Write};
use std::net::TcpStream;
use std::thread;
use std::time::Duration;

use futures::future::{self, Either};
use urepo_sys::real::Real;
use urepo_sys::sim::World;
use urepo_sys::{Error, Handler, Method, Request, Response, Sys};

fn echo() -> Handler {
    Box::new(|request: &Request| Response {
        status: 200,
        headers: vec![("content-type".to_owned(), "text/plain".to_owned())],
        body: format!(
            "{} {} {:?}",
            request.method.as_str(),
            request.url,
            request.headers
        )
        .into_bytes(),
    })
}

/// Sends `bytes` to a listener on this machine's runtime and reads what it
/// answers until it closes the connection.
fn exchange(real: &Real, handler: Handler, bytes: &'static [u8]) -> String {
    let serving = real.serve(0, handler).expect("a free port binds");
    let port = serving.port;
    let client = thread::spawn(move || {
        let mut stream = TcpStream::connect(("127.0.0.1", port)).expect("the listener accepts");
        stream.write_all(bytes).expect("the request is written");
        let mut answer = Vec::new();
        let _ = stream.read_to_end(&mut answer);
        String::from_utf8_lossy(&answer).into_owned()
    });
    let finished = async {
        while !client.is_finished() {
            real.sleep(Duration::from_millis(5)).await;
        }
    };
    let ended = real.block_on(future::select(serving.until_dropped, Box::pin(finished)));
    assert!(matches!(ended, Either::Right(_)), "the listener never ends");
    drop(ended);
    client.join().expect("the client does not panic")
}

#[test]
fn a_request_gets_the_answer_of_the_handler() {
    let real = Real::new().expect("the runtime starts");
    let answer = exchange(
        &real,
        echo(),
        b"GET /state.json?x=1 HTTP/1.1\r\nHost: 127.0.0.1\r\nAccept: */*\r\n\r\n",
    );
    assert!(answer.starts_with("HTTP/1.1 200 OK\r\n"), "{answer}");
    assert!(answer.contains("content-type: text/plain\r\n"), "{answer}");
    assert!(answer.contains("connection: close\r\n"), "{answer}");
    assert!(
        answer.ends_with("GET /state.json?x=1 [(\"host\", \"127.0.0.1\"), (\"accept\", \"*/*\")]"),
        "{answer}"
    );
}

#[test]
fn the_length_of_the_body_is_the_length_the_client_reads() {
    let real = Real::new().expect("the runtime starts");
    let answer = exchange(&real, echo(), b"GET / HTTP/1.1\r\n\r\n");
    let (head, body) = answer.split_once("\r\n\r\n").expect("a head ends");
    assert!(head.contains(&format!("content-length: {}", body.len())));
}

#[test]
fn a_method_the_world_does_not_know_is_a_405_before_the_handler() {
    let real = Real::new().expect("the runtime starts");
    let answer = exchange(&real, echo(), b"BREW / HTTP/1.1\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 405 Method Not Allowed\r\n"));
}

#[test]
fn a_head_that_is_not_http_is_a_400() {
    let real = Real::new().expect("the runtime starts");
    let answer = exchange(&real, echo(), b"hello\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 400 Bad Request\r\n"));
    let answer = exchange(&real, echo(), b"GET relative HTTP/1.1\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 400 Bad Request\r\n"));
    let answer = exchange(&real, echo(), b"GET / HTTP/1.1\r\nno colon\r\n\r\n");
    assert!(answer.starts_with("HTTP/1.1 400 Bad Request\r\n"));
}

#[test]
fn a_head_over_sixteen_kibibytes_is_a_431() {
    let real = Real::new().expect("the runtime starts");
    let long: &'static [u8] = Box::leak(
        format!("GET / HTTP/1.1\r\nx: {}\r\n\r\n", "a".repeat(20_000))
            .into_bytes()
            .into_boxed_slice(),
    );
    let answer = exchange(&real, echo(), long);
    assert!(answer.starts_with("HTTP/1.1 431 "), "{answer}");
}

#[test]
fn a_port_in_use_cannot_be_listened_on_again() {
    let real = Real::new().expect("the runtime starts");
    let first = real.serve(0, echo()).expect("a free port binds");
    let second = real.serve(first.port, echo());
    assert!(matches!(second, Err(Error::Network { .. })));
}

/// Once its listener is dropped, its handler answers nothing on its port. A
/// test running beside this one may bind the freed port, so a connection
/// that is accepted must at least not reach the dropped handler.
#[test]
fn a_dropped_listener_closes_its_port() {
    let real = Real::new().expect("the runtime starts");
    let marker = format!("dropped listener {:016x}", real.random());
    let body = marker.clone().into_bytes();
    let handler: Handler = Box::new(move |_: &Request| Response {
        status: 200,
        headers: Vec::new(),
        body: body.clone(),
    });
    let port = real.serve(0, handler).expect("a free port binds").port;
    let Ok(mut stream) = TcpStream::connect(("127.0.0.1", port)) else {
        return;
    };
    stream
        .set_read_timeout(Some(Duration::from_secs(2)))
        .expect("a timeout is set");
    let _ = stream.write_all(b"GET / HTTP/1.1\r\nhost: 127.0.0.1\r\n\r\n");
    let mut answer = Vec::new();
    let _ = stream.read_to_end(&mut answer);
    assert!(
        !String::from_utf8_lossy(&answer).contains(&marker),
        "the dropped handler still answers on port {port}"
    );
}

fn get(url: &str) -> Request {
    Request {
        method: Method::Get,
        url: url.to_owned(),
        headers: Vec::new(),
        body: Vec::new(),
    }
}

#[test]
fn a_simulated_listener_answers_requests_sent_to_its_port() {
    let mut world = World::new(3);
    let outcome = world.run(async |sys| {
        let serving = sys.serve(0, echo()).expect("a free port binds");
        let url = format!("http://127.0.0.1:{}/state.json", serving.port);
        let reply = sys.http(get(&url)).await.expect("the listener answers");
        drop(serving);
        let after = sys.http(get(&url)).await;
        (reply, after)
    });
    let (reply, after) = outcome.finished().expect("the run is not killed");
    assert_eq!(reply.status, 200);
    assert!(String::from_utf8_lossy(&reply.body).starts_with("GET /state.json "));
    assert!(matches!(after, Err(Error::Network { .. })));
}

#[test]
fn a_simulated_port_in_use_is_refused_and_a_free_one_differs() {
    let mut world = World::new(4);
    let outcome = world.run(async |sys| {
        let first = sys.serve(0, echo()).expect("a free port binds");
        let second = sys.serve(0, echo()).expect("another free port binds");
        let taken = sys.serve(first.port, echo()).err();
        (first.port != second.port, taken)
    });
    let (differ, taken) = outcome.finished().expect("the run is not killed");
    assert!(differ);
    assert!(matches!(taken, Some(Error::Network { .. })));
}
