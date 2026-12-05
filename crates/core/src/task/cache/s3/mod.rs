//! A bucket of any service that speaks the S3 protocol, as the
//! [`Bucket`] of `[cache]`.

mod address;
mod credentials;
mod signature;

use std::time::Duration;

use futures::future::{self, Either};
use urepo_api::{Bucket, CacheConfig, ExtensionError};
use urepo_sys::{BoxFuture, Method, Request, Response, Sys};

use crate::task::cache::s3::address::Address;
use crate::task::cache::s3::credentials::Credentials;
use crate::task::cache::s3::signature::{Signer, Unsigned};

/// The region of a request when the caller names none. Services other than
/// Amazon's accept it too.
const DEFAULT_REGION: &str = "us-east-1";

/// How many times a call is sent when the service answers with an error.
const ATTEMPTS: u32 = 2;

/// How long a call waits for its answer. A file can be large, so this is a
/// limit on a call that stopped, not on a slow one.
const TIMEOUT: Duration = Duration::from_secs(120);

/// The wait before the second attempt.
const BACKOFF: Duration = Duration::from_secs(1);

/// The bucket of `[cache]`, reached with the key in the variables of the
/// caller: `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, and
/// `AWS_SESSION_TOKEN`, in the region of `AWS_REGION` or
/// `AWS_DEFAULT_REGION`. With `endpoint`, the bucket is named in the path
/// (`<endpoint>/<bucket>/<name>`); without it, by its host on Amazon S3.
/// Without a key, the calls are not signed, which a bucket that anyone can
/// read answers.
pub struct S3<'sys> {
    sys: &'sys dyn Sys,
    address: Address,
    endpoint: Option<String>,
    region: String,
    credentials: Option<Credentials>,
}

/// Whether `endpoint` is an `https://` address, or an `http://` address of
/// this machine.
fn secure(endpoint: &str) -> bool {
    if endpoint.starts_with("https://") {
        return true;
    }
    let Some(rest) = endpoint.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or_default();
    let host = match host.strip_prefix('[') {
        Some(bracketed) => bracketed.split(']').next().unwrap_or_default(),
        None => host.rsplit_once(':').map_or(host, |(name, _)| name),
    };
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|address| address.is_loopback())
}

impl<'sys> S3<'sys> {
    /// The bucket that `cache` names.
    ///
    /// # Errors
    ///
    /// When `bucket` is not an `s3://` address, or `endpoint` is not an
    /// `https://` address, with the fix. Only a loopback address may be
    /// `http://`, for a bucket on this machine.
    pub fn open(sys: &'sys dyn Sys, cache: &CacheConfig) -> Result<Self, ExtensionError> {
        let present = |name: &str| sys.variable(name).filter(|value| !value.is_empty());
        if let Some(endpoint) = &cache.endpoint
            && !secure(endpoint)
        {
            return Err(ExtensionError::new(format!(
                "endpoint = {endpoint:?} in [cache] is not an https:// address\n  fix: write endpoint = \"https://<host>\" in [cache] of urepo.toml"
            )));
        }
        Ok(Self {
            sys,
            address: Address::parse(&cache.bucket)?,
            endpoint: cache.endpoint.clone(),
            region: present("AWS_REGION")
                .or_else(|| present("AWS_DEFAULT_REGION"))
                .unwrap_or_else(|| DEFAULT_REGION.to_owned()),
            credentials: Credentials::from_variables(sys),
        })
    }

    /// The address as `[cache]` writes it, such as `s3://acme-cache`.
    #[must_use]
    pub fn address(&self) -> String {
        self.address.to_string()
    }

    /// Sends one call, and returns the answer once it is one that a second
    /// attempt cannot change.
    async fn send(
        &self,
        method: Method,
        name: &str,
        body: &[u8],
    ) -> Result<Response, ExtensionError> {
        let request = self.request(method, name, body);
        let mut reason = String::new();
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                self.sys.sleep(BACKOFF).await;
            }
            let exchange = self.sys.http(request.clone());
            let timeout = self.sys.sleep(TIMEOUT);
            match future::select(exchange, timeout).await {
                Either::Left((Ok(response), _)) if !is_transient(response.status) => {
                    return Ok(response);
                }
                Either::Left((Ok(response), _)) => {
                    reason = format!("it answered {}", response.status);
                }
                Either::Left((Err(error), _)) => return Err(self.failure(&error.to_string())),
                Either::Right(_) => return Err(self.failure("it did not answer in time")),
            }
        }
        Err(self.failure(&reason))
    }

    /// The error of a call that got `reason`.
    fn failure(&self, reason: &str) -> ExtensionError {
        ExtensionError::new(format!(
            "{} does not answer: {reason}\n  fix: check [cache] in urepo.toml, the network, and AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY",
            self.address
        ))
    }

    /// The request of a call, signed when the caller has a key.
    fn request(&self, method: Method, name: &str, body: &[u8]) -> Request {
        let key = if self.address.folder.is_empty() {
            name.to_owned()
        } else {
            format!("{}/{name}", self.address.folder)
        };
        let (origin, host, path) = self.locate(&key);
        let path = urepo_sys::percent_encode_path(&path);
        let mut headers = Vec::new();
        if let Some(credentials) = &self.credentials {
            let payload_hash = signature::sha256_hex(body);
            let date_time = signature::amz_date(self.sys.wall());
            let mut signed = vec![
                ("host", host.as_str()),
                ("x-amz-content-sha256", payload_hash.as_str()),
                ("x-amz-date", date_time.as_str()),
            ];
            if let Some(token) = &credentials.session_token {
                signed.push(("x-amz-security-token", token.as_str()));
            }
            let signer = Signer {
                credentials,
                region: &self.region,
                service: "s3",
            };
            let authorization = signer.authorization(&Unsigned {
                method: method.as_str(),
                path: &path,
                query: &[],
                headers: &signed,
                payload_hash: &payload_hash,
                date_time: &date_time,
            });
            headers.extend(
                signed
                    .iter()
                    .filter(|(name, _)| *name != "host")
                    .map(|(name, value)| ((*name).to_owned(), (*value).to_owned())),
            );
            headers.push(("authorization".to_owned(), authorization));
        }
        Request {
            method,
            url: format!("{origin}{path}"),
            headers,
            body: body.to_vec(),
        }
    }

    /// The scheme and host to send to, the host as a request names it, and
    /// the path, not yet encoded.
    fn locate(&self, key: &str) -> (String, String, String) {
        let bucket = &self.address.bucket;
        let path_style = |origin: &str| {
            let host = origin.split_once("://").map_or(origin, |(_, rest)| rest);
            let host = host.split('/').next().unwrap_or(host);
            (
                origin.to_owned(),
                host.to_owned(),
                format!("/{bucket}/{key}"),
            )
        };
        if let Some(endpoint) = &self.endpoint {
            return path_style(endpoint.trim_end_matches('/'));
        }
        let region = &self.region;
        if bucket.contains('.') {
            // A dot in the name of a bucket breaks the certificate of its host.
            return path_style(&format!("https://s3.{region}.amazonaws.com"));
        }
        let host = format!("{bucket}.s3.{region}.amazonaws.com");
        (format!("https://{host}"), host, format!("/{key}"))
    }
}

impl Bucket for S3<'_> {
    fn get<'a>(&'a self, name: &'a str) -> BoxFuture<'a, Result<Option<Vec<u8>>, ExtensionError>> {
        Box::pin(async move {
            let response = self.send(Method::Get, name, &[]).await?;
            match response.status {
                200 => Ok(Some(response.body)),
                404 => Ok(None),
                status => Err(self.failure(&format!("it answered {status} to a read"))),
            }
        })
    }

    fn put<'a>(
        &'a self,
        name: &'a str,
        bytes: &'a [u8],
    ) -> BoxFuture<'a, Result<(), ExtensionError>> {
        Box::pin(async move {
            let response = self.send(Method::Put, name, bytes).await?;
            match response.status {
                200..=299 => Ok(()),
                status => Err(self.failure(&format!("it answered {status} to a write"))),
            }
        })
    }
}

/// Whether a second attempt can get another answer: the service failed, or
/// two writes of one name met.
const fn is_transient(status: u16) -> bool {
    status >= 500 || status == 409
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::{Bucket as Served, World};

    use super::*;

    fn cache(endpoint: &str) -> CacheConfig {
        CacheConfig {
            bucket: "s3://acme-cache/ci".to_owned(),
            endpoint: Some(endpoint.to_owned()),
        }
    }

    #[test]
    fn a_file_put_in_the_bucket_comes_back_and_a_missing_one_is_none() {
        let mut world = World::new(3);
        world.set_variable("AWS_ACCESS_KEY_ID", "writer");
        world.set_variable("AWS_SECRET_ACCESS_KEY", "secret");
        world.serve(
            "https://s3.test/acme-cache",
            Served::new("https://s3.test/acme-cache")
                .allow_read("writer", "")
                .allow_write("writer", "ci/"),
        );
        let (put, got, missing) = world
            .run(async |sys| {
                let bucket = S3::open(sys, &cache("https://s3.test")).unwrap();
                (
                    bucket.put("files/x", b"bytes").await,
                    bucket.get("files/x").await,
                    bucket.get("files/y").await,
                )
            })
            .finished()
            .unwrap();
        assert_eq!(put, Ok(()));
        assert_eq!(got, Ok(Some(b"bytes".to_vec())));
        assert_eq!(missing, Ok(None));
        let served = world
            .service_mut::<Served>("https://s3.test/acme-cache")
            .unwrap();
        assert_eq!(served.object("ci/files/x"), Some(&b"bytes"[..]));
    }

    #[test]
    fn a_bucket_that_refuses_or_does_not_answer_is_an_error_with_the_fix() {
        let mut world = World::new(3);
        world.set_variable("AWS_ACCESS_KEY_ID", "reader");
        world.set_variable("AWS_SECRET_ACCESS_KEY", "secret");
        world.serve(
            "https://s3.test/acme-cache",
            Served::new("https://s3.test/acme-cache").allow_read("reader", ""),
        );
        let (refused, silent) = world
            .run(async |sys| {
                let bucket = S3::open(sys, &cache("https://s3.test")).unwrap();
                let silent = S3::open(sys, &cache("https://nowhere.test")).unwrap();
                (
                    bucket.put("files/x", b"bytes").await,
                    silent.get("files/x").await,
                )
            })
            .finished()
            .unwrap();
        for error in [refused.unwrap_err(), silent.unwrap_err()] {
            let error = error.to_string();
            assert!(
                error.contains("s3://acme-cache/ci does not answer") && error.contains("fix:"),
                "{error}"
            );
        }
    }

    #[test]
    fn only_https_or_this_machine_is_an_endpoint() {
        for good in [
            "https://s3.example.com",
            "http://127.0.0.1:9000",
            "http://localhost:9000/x",
            "http://[::1]:9000",
        ] {
            assert!(secure(good), "{good}");
        }
        for bad in [
            "http://s3.example.com",
            "http://127.0.0.1.example.com",
            "http://10.0.0.1",
            "ftp://x",
            "s3.test",
        ] {
            assert!(!secure(bad), "{bad}");
        }
    }

    #[test]
    fn a_bad_endpoint_is_refused_with_the_fix() {
        let mut world = World::new(3);
        let error = world
            .run(async |sys| S3::open(sys, &cache("s3.test")).err())
            .finished()
            .unwrap()
            .unwrap()
            .to_string();
        assert!(
            error.contains("endpoint") && error.contains("fix:"),
            "{error}"
        );
    }
}
