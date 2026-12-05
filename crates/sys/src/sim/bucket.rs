//! A bucket that speaks enough of S3 for the calls of the cache.

use std::collections::{BTreeMap, HashMap};
use std::fmt::Write as _;

use crate::clock::Timestamp;
use crate::http::{self, Method, Request, Response};
use crate::sim::service::Service;

/// The most keys one page of a listing holds, as S3's own limit.
const MAX_KEYS: usize = 1000;

/// A bucket kept in a simulated world, which answers the calls the cache
/// makes: `GET`, `HEAD`, `PUT` with and without `If-None-Match: *`,
/// `DELETE`, and the listing of `list-type=2` with a prefix and a
/// continuation token.
///
/// The bucket is addressed by its base URL, such as `https://s3.test/bucket`
/// for path-style addressing or `https://bucket.s3.eu-west-1.amazonaws.com`
/// for virtual-hosted addressing; serve it at that URL. It does not check
/// a signature. It finds the access key id in the `Authorization` header and
/// answers `403` unless the id was granted what the call needs, which is how
/// a test says that one set of credentials may write under `trusted/` and
/// another may not. A prefix matches the start of a key as written, so end
/// it with `/`; the empty prefix is the whole bucket.
///
/// Its objects live in the world across runs. A test reads them back with
/// [`World::service_mut`](crate::sim::World::service_mut).
pub struct Bucket {
    base: String,
    objects: BTreeMap<String, Object>,
    grants: HashMap<String, Grant>,
    page_size: Option<usize>,
}

/// Prefixes an access key may read from or write under.
#[derive(Default)]
struct Grant {
    read: Vec<String>,
    write: Vec<String>,
}

/// Stored bytes and last-modified timestamp for one bucket key.
struct Object {
    bytes: Vec<u8>,
    modified: Timestamp,
}

/// What a call needs.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    Read,
    Write,
}

impl Bucket {
    /// An empty bucket at `base`, which grants nothing.
    #[must_use]
    pub fn new(base: impl Into<String>) -> Self {
        Self {
            base: base.into().trim_end_matches('/').to_owned(),
            objects: BTreeMap::new(),
            grants: HashMap::new(),
            page_size: None,
        }
    }

    /// Lets the access key `access_key_id` read the keys that start with
    /// `prefix`, and list under it.
    #[must_use]
    pub fn allow_read(mut self, access_key_id: &str, prefix: &str) -> Self {
        self.grants
            .entry(access_key_id.to_owned())
            .or_default()
            .read
            .push(prefix.to_owned());
        self
    }

    /// Lets the access key `access_key_id` write and delete the keys that
    /// start with `prefix`.
    #[must_use]
    pub fn allow_write(mut self, access_key_id: &str, prefix: &str) -> Self {
        self.grants
            .entry(access_key_id.to_owned())
            .or_default()
            .write
            .push(prefix.to_owned());
        self
    }

    /// Makes a listing hold at most `keys` keys a page, so that a test
    /// reaches the continuation.
    #[must_use]
    pub const fn page_size(mut self, keys: usize) -> Self {
        self.page_size = Some(keys);
        self
    }

    /// Puts an object in place of the one there, without any check, as an
    /// earlier run or another machine would have.
    pub fn put_object(&mut self, key: &str, bytes: impl Into<Vec<u8>>, modified: Timestamp) {
        self.objects.insert(
            key.to_owned(),
            Object {
                bytes: bytes.into(),
                modified,
            },
        );
    }

    /// The bytes of the object `key`.
    #[must_use]
    pub fn object(&self, key: &str) -> Option<&[u8]> {
        self.objects.get(key).map(|object| object.bytes.as_slice())
    }

    /// Every key, in order.
    pub fn keys(&self) -> impl Iterator<Item = &str> {
        self.objects.keys().map(String::as_str)
    }

    /// Removes the object `key`, as a lifecycle rule would.
    pub fn remove_object(&mut self, key: &str) {
        self.objects.remove(key);
    }

    fn permitted(&self, request: &Request, need: Need, key: &str) -> bool {
        let Some(access_key_id) = access_key_id(request) else {
            return false;
        };
        let Some(grant) = self.grants.get(&access_key_id) else {
            return false;
        };
        let prefixes = match need {
            Need::Read => &grant.read,
            Need::Write => &grant.write,
        };
        prefixes.iter().any(|prefix| key.starts_with(prefix))
    }

    fn put(&mut self, request: &Request, key: &str, at: Timestamp) -> Response {
        let exclusive = request.header("if-none-match") == Some("*");
        if exclusive && self.objects.contains_key(key) {
            return error(
                412,
                "PreconditionFailed",
                "At least one of the pre-conditions you specified did not hold",
            );
        }
        self.put_object(key, request.body.clone(), at);
        found(&request.body, Vec::new())
    }

    fn list(&self, query: &[(String, String)]) -> Response {
        let find = |name: &str| {
            query
                .iter()
                .find(|(key, _)| key == name)
                .map(|(_, value)| value.as_str())
        };
        let prefix = find("prefix").unwrap_or("");
        let after = find("continuation-token").unwrap_or("");
        let limit = find("max-keys")
            .and_then(|keys| keys.parse().ok())
            .unwrap_or(MAX_KEYS)
            .min(self.page_size.unwrap_or(MAX_KEYS));
        let mut matching = self
            .objects
            .iter()
            .filter(|(key, _)| key.starts_with(prefix) && key.as_str() > after);
        let page: Vec<_> = matching.by_ref().take(limit).collect();
        let truncated = matching.next().is_some();
        let mut xml =
            String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<ListBucketResult>");
        let _written = write!(
            xml,
            "<Prefix>{}</Prefix><KeyCount>{}</KeyCount><IsTruncated>{truncated}</IsTruncated>",
            escape(prefix),
            page.len()
        );
        if let (true, Some((last, _))) = (truncated, page.last()) {
            let _written = write!(
                xml,
                "<NextContinuationToken>{}</NextContinuationToken>",
                escape(last)
            );
        }
        for (key, object) in page {
            let modified = object.modified.to_string().replace('Z', ".000Z");
            let _written = write!(
                xml,
                "<Contents><Key>{}</Key><LastModified>{modified}</LastModified><Size>{}</Size></Contents>",
                escape(key),
                object.bytes.len()
            );
        }
        xml.push_str("</ListBucketResult>");
        reply(200, xml.into_bytes())
    }
}

impl Service for Bucket {
    fn answer(&mut self, request: &Request, at: Timestamp) -> Response {
        let Some(rest) = request.url.strip_prefix(&self.base) else {
            return error(404, "NoSuchBucket", "The specified bucket does not exist");
        };
        let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
        let key = http::percent_decode(path.trim_start_matches('/'));
        let query: Vec<(String, String)> = query
            .split('&')
            .filter(|pair| !pair.is_empty())
            .map(|pair| {
                let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
                (http::percent_decode(name), http::percent_decode(value))
            })
            .collect();
        let listing = key.is_empty() && request.method == Method::Get;
        let (need, scope) = match request.method {
            Method::Get if listing => (
                Need::Read,
                query
                    .iter()
                    .find(|(name, _)| name == "prefix")
                    .map_or_else(String::new, |(_, prefix)| prefix.clone()),
            ),
            Method::Get | Method::Head => (Need::Read, key.clone()),
            Method::Put | Method::Delete => (Need::Write, key.clone()),
            Method::Post | Method::Patch => {
                return error(
                    405,
                    "MethodNotAllowed",
                    "The specified method is not allowed",
                );
            }
        };
        if !self.permitted(request, need, &scope) {
            return error(403, "AccessDenied", "Access Denied");
        }
        match request.method {
            Method::Get if listing => self.list(&query),
            Method::Get => self.objects.get(&key).map_or_else(
                || error(404, "NoSuchKey", "The specified key does not exist"),
                |object| found(&object.bytes, object.bytes.clone()),
            ),
            Method::Head => self.objects.get(&key).map_or_else(
                || reply(404, Vec::new()),
                |object| found(&object.bytes, Vec::new()),
            ),
            Method::Put => self.put(request, &key, at),
            Method::Delete => {
                self.objects.remove(&key);
                reply(204, Vec::new())
            }
            Method::Post | Method::Patch => error(
                405,
                "MethodNotAllowed",
                "The specified method is not allowed",
            ),
        }
    }
}

/// The `ETag` header of `bytes`, which only has to differ between contents.
fn etag(bytes: &[u8]) -> (String, String) {
    let hash = crate::sim::trace::fnv1a(bytes);
    ("etag".to_owned(), format!("\"{hash:016x}\""))
}

fn reply(status: u16, body: Vec<u8>) -> Response {
    Response {
        status,
        headers: Vec::new(),
        body,
    }
}

fn found(bytes: &[u8], body: Vec<u8>) -> Response {
    Response {
        status: 200,
        headers: vec![
            etag(bytes),
            ("content-length".to_owned(), bytes.len().to_string()),
        ],
        body,
    }
}

fn error(status: u16, code: &str, message: &str) -> Response {
    let xml = format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<Error><Code>{code}</Code><Message>{message}</Message></Error>"
    );
    reply(status, xml.into_bytes())
}

/// The access key id of the `Credential=` part of an `Authorization` header.
fn access_key_id(request: &Request) -> Option<String> {
    let authorization = request.header("authorization")?;
    let (_, credential) = authorization.split_once("Credential=")?;
    let (id, _) = credential.split_once('/')?;
    Some(id.to_owned())
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
