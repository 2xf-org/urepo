//! A strict HTTP/1.1 server on the loopback address, for read-only pages.
//!
//! It reads one request from each connection, answers it, and closes the
//! connection. The head of a request is at most 16 KiB and must arrive in ten
//! seconds; a request it cannot parse is a 400 and a method the handler does
//! not know is a 405. A body is never read.

use std::net::{Ipv4Addr, SocketAddr, TcpListener};
use std::time::Duration;

use futures::future::FutureExt as _;
use futures::stream::{FuturesUnordered, StreamExt as _};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener as AsyncListener, TcpStream};

use crate::error::{Error, Result};
use crate::http::{Method, Request, Response};
use crate::serve::Handler;

/// The most bytes a request's head may take.
const MOST_HEAD: usize = 16 * 1024;

/// How long a client has to send its head.
const HEAD_TIME: Duration = Duration::from_secs(10);

/// Binds `port` on `127.0.0.1`, and on no other address, so that only this
/// machine can connect. Port 0 asks the system for a free one.
pub(crate) fn bind(port: u16) -> Result<TcpListener> {
    let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
    let listener = TcpListener::bind(address).map_err(|error| Error::Network {
        url: address.to_string(),
        reason: format!("cannot listen: {error}"),
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|error| Error::Network {
            url: address.to_string(),
            reason: format!("cannot listen: {error}"),
        })?;
    Ok(listener)
}

/// The port a listener is bound to.
pub(crate) fn port(listener: &TcpListener) -> Result<u16> {
    listener
        .local_addr()
        .map(|address| address.port())
        .map_err(|error| Error::Network {
            url: "127.0.0.1".to_owned(),
            reason: format!("cannot read the port: {error}"),
        })
}

/// Answers the connections of `listener` with `handler`, for as long as the
/// future is polled. It must run inside a Tokio runtime.
pub(crate) async fn serve(listener: TcpListener, handler: Handler) {
    let Ok(listener) = AsyncListener::from_std(listener) else {
        return;
    };
    let mut open = FuturesUnordered::new();
    loop {
        let accepting = listener.accept().fuse();
        futures::pin_mut!(accepting);
        futures::select! {
            accepted = accepting => {
                if let Ok((stream, _)) = accepted {
                    open.push(exchange(stream, &handler));
                }
            }
            _ = open.select_next_some() => {}
        }
    }
}

/// Reads one request from `stream`, answers it, and closes the connection.
/// A client that goes away is not an error worth reporting.
async fn exchange(mut stream: TcpStream, handler: &Handler) {
    let response = match tokio::time::timeout(HEAD_TIME, read_head(&mut stream)).await {
        Ok(Ok(head)) => answer(&head, handler),
        Ok(Err(refusal)) => refusal,
        Err(_) => status(408),
    };
    let _ = stream.write_all(&encode(&response)).await;
    let _ = stream.shutdown().await;
}

/// The bytes of a request's head, without the blank line that ends it.
async fn read_head(stream: &mut TcpStream) -> std::result::Result<Vec<u8>, Response> {
    let mut head = Vec::new();
    let mut chunk = [0_u8; 1024];
    loop {
        if let Some(end) = head.windows(4).position(|window| window == b"\r\n\r\n") {
            head.truncate(end);
            return Ok(head);
        }
        if head.len() > MOST_HEAD {
            return Err(status(431));
        }
        match stream.read(&mut chunk).await {
            Ok(0) | Err(_) => return Err(status(400)),
            Ok(count) => head.extend_from_slice(&chunk[..count]),
        }
    }
}

/// The response to a request head: the handler's for a method it knows, a
/// 405 for another, and a 400 for a head that is not HTTP/1.
fn answer(head: &[u8], handler: &Handler) -> Response {
    let Ok(text) = std::str::from_utf8(head) else {
        return status(400);
    };
    let mut lines = text.split("\r\n");
    let mut words = lines.next().unwrap_or_default().split(' ');
    let (Some(method), Some(target), Some(version), None) =
        (words.next(), words.next(), words.next(), words.next())
    else {
        return status(400);
    };
    if !version.starts_with("HTTP/1.") || !target.starts_with('/') {
        return status(400);
    }
    let mut headers = Vec::new();
    for line in lines {
        let Some((name, value)) = line.split_once(':') else {
            return status(400);
        };
        headers.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
    }
    let Some(method) = method_of(method) else {
        return status(405);
    };
    handler(&Request {
        method,
        url: target.to_owned(),
        headers,
        body: Vec::new(),
    })
}

fn method_of(word: &str) -> Option<Method> {
    [
        Method::Get,
        Method::Head,
        Method::Post,
        Method::Put,
        Method::Patch,
        Method::Delete,
    ]
    .into_iter()
    .find(|method| method.as_str() == word)
}

/// A response with no body, for a request the server itself refuses.
fn status(status: u16) -> Response {
    Response {
        status,
        headers: Vec::new(),
        body: Vec::new(),
    }
}

/// The response as HTTP/1.1 writes it, closing the connection after it.
fn encode(response: &Response) -> Vec<u8> {
    let mut text = format!(
        "HTTP/1.1 {} {}\r\n",
        response.status,
        reason(response.status)
    );
    for (name, value) in &response.headers {
        if !name.eq_ignore_ascii_case("content-length") && !name.eq_ignore_ascii_case("connection")
        {
            text.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    text.push_str(&format!(
        "content-length: {}\r\nconnection: close\r\n\r\n",
        response.body.len()
    ));
    let mut bytes = text.into_bytes();
    bytes.extend_from_slice(&response.body);
    bytes
}

/// The phrase that follows a status code.
const fn reason(status: u16) -> &'static str {
    match status {
        200 => "OK",
        400 => "Bad Request",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        408 => "Request Timeout",
        431 => "Request Header Fields Too Large",
        _ => "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_listener_is_bound_to_the_loopback_address_only() {
        let listener = bind(0).expect("a free port binds");
        let address = listener
            .local_addr()
            .expect("a bound socket has an address");
        assert!(address.ip().is_loopback());
        assert_eq!(address.ip(), Ipv4Addr::LOCALHOST);
    }
}
