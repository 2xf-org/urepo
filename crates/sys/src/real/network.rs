//! HTTP exchanges in the real world.

use crate::error::{Error, Result};
use crate::http::{Method, Request, Response};

/// Sends `request` with `client` and reads the whole response.
pub(crate) async fn send(client: &reqwest::Client, request: Request) -> Result<Response> {
    let Request {
        method,
        url,
        headers,
        body,
    } = request;
    let failure = |error: reqwest::Error| Error::Network {
        url: url.clone(),
        reason: error.to_string(),
    };
    let method = match method {
        Method::Get => reqwest::Method::GET,
        Method::Head => reqwest::Method::HEAD,
        Method::Post => reqwest::Method::POST,
        Method::Put => reqwest::Method::PUT,
        Method::Patch => reqwest::Method::PATCH,
        Method::Delete => reqwest::Method::DELETE,
    };
    let mut builder = client.request(method, &url);
    for (name, value) in &headers {
        builder = builder.header(name, value);
    }
    let response = builder.body(body).send().await.map_err(failure)?;
    let status = response.status().as_u16();
    let headers = response
        .headers()
        .iter()
        .map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            (name.as_str().to_owned(), value)
        })
        .collect();
    let body = response.bytes().await.map_err(failure)?.to_vec();
    Ok(Response {
        status,
        headers,
        body,
    })
}
