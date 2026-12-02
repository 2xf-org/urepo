//! The bucket model: what it answers to the calls of the store, and what it
//! keeps across runs.

use std::time::Duration;

use urepo_sys::sim::{Bucket, Outcome, World};
use urepo_sys::{Method, Request, Response, Sys, Timestamp};

const BASE: &str = "https://s3.test/bucket";

fn signed(method: Method, path: &str, access_key_id: Option<&str>, body: &[u8]) -> Request {
    let mut headers = Vec::new();
    if let Some(id) = access_key_id {
        headers.push((
            "Authorization".to_owned(),
            format!(
                "AWS4-HMAC-SHA256 Credential={id}/20261201/us-east-1/s3/aws4_request, SignedHeaders=host, Signature=00"
            ),
        ));
    }
    Request {
        method,
        url: format!("{BASE}{path}"),
        headers,
        body: body.to_vec(),
    }
}

fn conditional(mut request: Request) -> Request {
    request
        .headers
        .push(("if-none-match".to_owned(), "*".to_owned()));
    request
}

fn world(bucket: Bucket) -> World {
    let mut world = World::new(1);
    world.serve(BASE, bucket);
    world
}

fn send(world: &mut World, requests: Vec<Request>) -> Vec<Response> {
    let Outcome::Finished(responses) = world.run(async move |sys: &dyn Sys| {
        let mut responses = Vec::new();
        for request in requests {
            responses.push(sys.http(request).await.expect("the world answers"));
        }
        responses
    }) else {
        panic!("the run is not killed");
    };
    responses
}

fn statuses(responses: &[Response]) -> Vec<u16> {
    responses.iter().map(|response| response.status).collect()
}

#[test]
fn a_put_is_read_back_by_get_and_head() {
    let mut world = world(Bucket::new(BASE).allow_read("ID", "").allow_write("ID", ""));
    let responses = send(
        &mut world,
        vec![
            signed(Method::Put, "/a/b", Some("ID"), b"bytes"),
            signed(Method::Get, "/a/b", Some("ID"), b""),
            signed(Method::Head, "/a/b", Some("ID"), b""),
            signed(Method::Get, "/a/missing", Some("ID"), b""),
            signed(Method::Head, "/a/missing", Some("ID"), b""),
        ],
    );
    assert_eq!(statuses(&responses), [200, 200, 200, 404, 404]);
    assert_eq!(responses[1].body, b"bytes");
    assert_eq!(responses[2].header("content-length"), Some("5"));
}

#[test]
fn a_conditional_put_of_a_taken_key_is_refused_and_changes_nothing() {
    let mut world = world(Bucket::new(BASE).allow_write("ID", ""));
    let responses = send(
        &mut world,
        vec![
            conditional(signed(Method::Put, "/key", Some("ID"), b"first")),
            conditional(signed(Method::Put, "/key", Some("ID"), b"second")),
        ],
    );
    assert_eq!(statuses(&responses), [200, 412]);
    let bucket = world.service_mut::<Bucket>(BASE).expect("it is served");
    assert_eq!(bucket.object("key"), Some(&b"first"[..]));
}

#[test]
fn an_unconditional_put_replaces_the_object() {
    let mut world = world(Bucket::new(BASE).allow_write("ID", ""));
    send(
        &mut world,
        vec![
            signed(Method::Put, "/key", Some("ID"), b"first"),
            signed(Method::Put, "/key", Some("ID"), b"second"),
        ],
    );
    let bucket = world.service_mut::<Bucket>(BASE).expect("it is served");
    assert_eq!(bucket.object("key"), Some(&b"second"[..]));
}

#[test]
fn an_access_key_writes_only_under_its_prefixes() {
    let mut world = world(
        Bucket::new(BASE)
            .allow_write("PR", "pr/1042/")
            .allow_write("MAIN", "trusted/"),
    );
    let responses = send(
        &mut world,
        vec![
            signed(Method::Put, "/pr/1042/v1/a", Some("PR"), b"x"),
            signed(Method::Put, "/trusted/v1/a", Some("PR"), b"x"),
            signed(Method::Put, "/trusted/v1/a", Some("MAIN"), b"x"),
            signed(Method::Put, "/trusted/v1/b", Some("UNKNOWN"), b"x"),
            signed(Method::Put, "/trusted/v1/b", None, b"x"),
        ],
    );
    assert_eq!(statuses(&responses), [200, 403, 200, 403, 403]);
    let bucket = world.service_mut::<Bucket>(BASE).expect("it is served");
    let keys: Vec<&str> = bucket.keys().collect();
    assert_eq!(keys, ["pr/1042/v1/a", "trusted/v1/a"]);
}

#[test]
fn a_read_needs_a_grant_too() {
    let mut bucket = Bucket::new(BASE).allow_read("ID", "trusted/");
    bucket.put_object("pr/1/a", b"x", Timestamp::default());
    bucket.put_object("trusted/a", b"x", Timestamp::default());
    let mut world = world(bucket);
    let responses = send(
        &mut world,
        vec![
            signed(Method::Get, "/trusted/a", Some("ID"), b""),
            signed(Method::Get, "/pr/1/a", Some("ID"), b""),
            signed(Method::Get, "/?list-type=2&prefix=pr%2F", Some("ID"), b""),
        ],
    );
    assert_eq!(statuses(&responses), [200, 403, 403]);
}

#[test]
fn a_delete_removes_the_object_and_is_a_write() {
    let mut bucket = Bucket::new(BASE).allow_write("ID", "trusted/");
    bucket.put_object("trusted/a", b"x", Timestamp::default());
    bucket.put_object("pr/1/a", b"x", Timestamp::default());
    let mut world = world(bucket);
    let responses = send(
        &mut world,
        vec![
            signed(Method::Delete, "/trusted/a", Some("ID"), b""),
            signed(Method::Delete, "/pr/1/a", Some("ID"), b""),
        ],
    );
    assert_eq!(statuses(&responses), [204, 403]);
    let bucket = world.service_mut::<Bucket>(BASE).expect("it is served");
    assert_eq!(bucket.keys().collect::<Vec<_>>(), ["pr/1/a"]);
}

#[test]
fn a_listing_pages_by_prefix_with_a_continuation() {
    let mut bucket = Bucket::new(BASE).allow_read("ID", "").page_size(2);
    for key in ["a/1", "a/2", "a/3", "a/4", "a/5", "b/1"] {
        bucket.put_object(
            key,
            key.as_bytes(),
            Timestamp::from_unix(Duration::from_secs(1_796_133_731)),
        );
    }
    let mut world = world(bucket);
    let first = send(
        &mut world,
        vec![signed(
            Method::Get,
            "?list-type=2&prefix=a%2F",
            Some("ID"),
            b"",
        )],
    );
    let body = String::from_utf8(first[0].body.clone()).expect("the listing is text");
    assert!(
        body.contains("<Key>a/1</Key>") && body.contains("<Key>a/2</Key>"),
        "{body}"
    );
    assert!(!body.contains("<Key>a/3</Key>"), "{body}");
    assert!(body.contains("<IsTruncated>true</IsTruncated>"), "{body}");
    assert!(
        body.contains("<NextContinuationToken>a/2</NextContinuationToken>"),
        "{body}"
    );
    assert!(
        body.contains("<LastModified>2026-12-01T14:02:11.000Z</LastModified>"),
        "{body}"
    );

    let last = send(
        &mut world,
        vec![signed(
            Method::Get,
            "/?list-type=2&prefix=a%2F&continuation-token=a%2F4",
            Some("ID"),
            b"",
        )],
    );
    let body = String::from_utf8(last[0].body.clone()).expect("the listing is text");
    assert!(
        body.contains("<Key>a/5</Key>") && !body.contains("<Key>a/4</Key>"),
        "{body}"
    );
    assert!(body.contains("<IsTruncated>false</IsTruncated>"), "{body}");
    assert!(!body.contains("NextContinuationToken"), "{body}");
}

#[test]
fn the_objects_stay_in_the_world_across_runs() {
    let mut world = world(Bucket::new(BASE).allow_read("ID", "").allow_write("ID", ""));
    send(
        &mut world,
        vec![signed(Method::Put, "/key", Some("ID"), b"kept")],
    );
    let again = send(
        &mut world,
        vec![signed(Method::Get, "/key", Some("ID"), b"")],
    );
    assert_eq!(again[0].body, b"kept");
}

#[test]
fn percent_escapes_in_a_key_are_read() {
    let mut world = world(Bucket::new(BASE).allow_write("ID", ""));
    send(
        &mut world,
        vec![signed(Method::Put, "/dir/a%20b", Some("ID"), b"x")],
    );
    let bucket = world.service_mut::<Bucket>(BASE).expect("it is served");
    assert_eq!(bucket.keys().collect::<Vec<_>>(), ["dir/a b"]);
}
