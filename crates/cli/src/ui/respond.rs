//! The answers of `urepo ui`: a pure function from the document and a request
//! to a response.

use urepo_sys::{Method, Request, Response};

use crate::panes::Document;

/// The page, which is the same for every request.
const PAGE: &str = include_str!("page.html");

/// What the page may load and run: itself and the document it polls.
const POLICY: &str =
    "default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'";

/// Answers `request` from `document`. Every route is a `GET`, so any other
/// method is a 405 whatever the path; a request meant for another host name
/// than this machine's is refused, so that a page on the internet cannot
/// read the document through the browser.
pub(crate) fn respond(document: &Document, request: &Request) -> Response {
    if !local_host(request) {
        return text(403, "this server answers only for the loopback address\n");
    }
    if request.method != Method::Get {
        let mut response = text(405, "this server is read only: every route is a GET\n");
        response
            .headers
            .push(("allow".to_owned(), "GET".to_owned()));
        return response;
    }
    let path = request.url.split('?').next().unwrap_or_default();
    match path {
        "/" => page(),
        "/document.json" => json(document),
        _ => text(404, "there is nothing at this address\n"),
    }
}

/// Whether the request's `Host` names this machine, or is absent.
fn local_host(request: &Request) -> bool {
    let Some(host) = request.header("host") else {
        return true;
    };
    let name = match host.strip_prefix('[') {
        Some(rest) => rest.split(']').next().map(|inner| format!("[{inner}]")),
        None => host.split(':').next().map(str::to_owned),
    };
    matches!(name.as_deref(), Some("127.0.0.1" | "localhost" | "[::1]"))
}

fn page() -> Response {
    Response {
        status: 200,
        headers: headers("text/html; charset=utf-8"),
        body: PAGE.as_bytes().to_vec(),
    }
}

fn json(document: &Document) -> Response {
    Response {
        status: 200,
        headers: headers("application/json"),
        body: serde_json::to_vec(document).expect("a document serializes: it has only plain data"),
    }
}

fn text(status: u16, message: &str) -> Response {
    Response {
        status,
        headers: headers("text/plain; charset=utf-8"),
        body: message.as_bytes().to_vec(),
    }
}

/// The headers every answer carries: its type, no caching, and the policy.
fn headers(content_type: &str) -> Vec<(String, String)> {
    [
        ("content-type", content_type),
        ("cache-control", "no-store"),
        ("content-security-policy", POLICY),
        ("x-content-type-options", "nosniff"),
    ]
    .into_iter()
    .map(|(name, value)| (name.to_owned(), value.to_owned()))
    .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::panes::{Pane, fixture};

    fn request(method: Method, url: &str, host: Option<&str>) -> Request {
        Request {
            method,
            url: url.to_owned(),
            headers: host
                .map(|host| vec![("host".to_owned(), host.to_owned())])
                .unwrap_or_default(),
            body: Vec::new(),
        }
    }

    fn get(url: &str) -> Response {
        respond(
            &fixture::document(),
            &request(Method::Get, url, Some("127.0.0.1:4000")),
        )
    }

    #[test]
    fn the_root_is_one_html_page_with_the_three_panes() {
        let response = get("/");
        assert_eq!(response.status, 200);
        assert!(response.headers.contains(&(
            "content-type".to_owned(),
            "text/html; charset=utf-8".to_owned()
        )));
        let page = String::from_utf8(response.body).unwrap();
        assert!(page.starts_with("<!doctype html>"));
        for pane in [Pane::Tasks, Pane::Output, Pane::Release] {
            assert!(
                page.contains(&format!("<h2>{}</h2>", pane.title())),
                "{pane:?}"
            );
        }
    }

    #[test]
    fn the_page_loads_nothing_from_outside_and_is_told_so() {
        let response = get("/");
        let page = String::from_utf8(response.body.clone()).unwrap();
        assert!(!page.contains("http://") && !page.contains("https://"));
        assert!(!page.contains("src=") && !page.contains("<link"));
        let policy = response
            .headers
            .iter()
            .find(|(name, _)| name == "content-security-policy")
            .map(|(_, value)| value.as_str())
            .unwrap();
        assert!(policy.starts_with("default-src 'none'"));
        assert!(page.contains("prefers-color-scheme: dark"));
    }

    #[test]
    fn the_page_writes_the_words_of_the_terminal_view() {
        let page = String::from_utf8(get("/").body).unwrap();
        for words in [
            "release status is not available: ",
            "reading the release status",
            "no output yet",
            "no tasks here",
            "\"held by\"",
            "disagrees in",
            " is live on ",
            "\"running\"",
            " instances\"",
        ] {
            assert!(page.contains(words), "{words}");
        }
    }

    #[test]
    fn the_document_is_the_json_of_the_document() {
        let response = get("/document.json");
        assert_eq!(response.status, 200);
        let served: Value = serde_json::from_slice(&response.body).unwrap();
        assert_eq!(served, serde_json::to_value(fixture::document()).unwrap());
        assert!(
            response
                .headers
                .contains(&("content-type".to_owned(), "application/json".to_owned()))
        );
    }

    #[test]
    fn a_query_does_not_change_the_route() {
        assert_eq!(get("/document.json?now=1").status, 200);
        assert_eq!(get("/?x=1").status, 200);
    }

    #[test]
    fn any_other_path_is_a_404() {
        for path in [
            "/index.html",
            "/document",
            "/document.json/",
            "/../etc/passwd",
            "/favicon.ico",
        ] {
            assert_eq!(get(path).status, 404, "{path}");
        }
    }

    #[test]
    fn every_method_but_get_is_a_405_on_every_path() {
        for method in [
            Method::Head,
            Method::Post,
            Method::Put,
            Method::Patch,
            Method::Delete,
        ] {
            for path in ["/", "/document.json", "/run", "/nothing"] {
                let response = respond(&fixture::document(), &request(method, path, None));
                assert_eq!(response.status, 405, "{method:?} {path}");
                assert!(
                    response
                        .headers
                        .contains(&("allow".to_owned(), "GET".to_owned()))
                );
            }
        }
    }

    #[test]
    fn a_request_for_another_host_name_is_refused() {
        let document = fixture::document();
        for host in [
            "evil.example",
            "evil.example:80",
            "127.0.0.1.evil.example",
            "[::2]:80",
        ] {
            let response = respond(
                &document,
                &request(Method::Get, "/document.json", Some(host)),
            );
            assert_eq!(response.status, 403, "{host}");
        }
        for host in [
            "127.0.0.1:50000",
            "localhost:50000",
            "localhost",
            "[::1]:50000",
        ] {
            let response = respond(
                &document,
                &request(Method::Get, "/document.json", Some(host)),
            );
            assert_eq!(response.status, 200, "{host}");
        }
    }
}
