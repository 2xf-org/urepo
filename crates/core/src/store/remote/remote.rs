//! The remote store: a bucket of any service that speaks the S3 interface.

use std::time::Duration;

use futures::future::{self, Either};
use urepo_sys::{Method, Request, Response, Sys};

use crate::store::objects::Objects;
use crate::store::remote::credentials::Credentials;
use crate::store::remote::remote_address::RemoteAddress;
use crate::store::remote::remote_objects::RemoteObjects;
use crate::store::remote::signature::{self, Signer, Unsigned};
use crate::store::store_error::StoreError;

/// The region used when the caller names none, which is also the region
/// that S3-compatible services ask for.
const DEFAULT_REGION: &str = "us-east-1";

/// How many times a call is sent before it fails.
const ATTEMPTS: u32 = 3;

/// How long a call may wait for its answer. A blob can be large, so this is
/// a limit on a call that has stopped, not on a slow one.
const TIMEOUT: Duration = Duration::from_secs(600);

/// The wait before the second attempt, doubled before each later one.
const BACKOFF: Duration = Duration::from_secs(1);

/// What a write requires of the object that is already there.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Condition {
    /// Nothing.
    Unconditional,
    /// That there is none: `If-None-Match: *`.
    Absent,
}

/// One call to the bucket.
pub(crate) struct Call<'a> {
    pub(crate) method: Method,
    /// The object's key, relative to the bucket. Empty for the bucket itself.
    pub(crate) key: &'a str,
    pub(crate) query: &'a [(&'a str, &'a str)],
    pub(crate) body: &'a [u8],
    pub(crate) condition: Condition,
}

/// A bucket that holds a store, reached with the caller's credentials.
///
/// Everything it needs comes from the caller's variables. The store's own
/// variables win over the standard AWS ones, so a tool that sets the AWS
/// variables for itself never moves the store:
/// `UREPO_STORE_ACCESS_KEY_ID`, `UREPO_STORE_SECRET_ACCESS_KEY` and
/// `UREPO_STORE_SESSION_TOKEN`, else `AWS_ACCESS_KEY_ID`,
/// `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN`, for the key;
/// `UREPO_STORE_REGION`, else `AWS_REGION` or `AWS_DEFAULT_REGION`, for the
/// region (`us-east-1` when none is set); and `UREPO_STORE_ENDPOINT`, else
/// `AWS_ENDPOINT_URL`, for a service other than Amazon's.
/// With an endpoint the bucket is addressed in the path
/// (`https://endpoint/bucket/key`); without one it is addressed by host
/// (`https://bucket.s3.region.amazonaws.com/key`). Without a key the calls
/// are sent unsigned, which a bucket that allows anonymous reads answers.
///
/// Every call is signed with Signature Version 4, waits at most ten minutes
/// for an answer and is sent up to three times when it gets no answer, a
/// server error or a conflict between concurrent writes. A conditional write
/// that is sent twice is safe: the second finds the first and counts as done.
pub struct Remote<'sys> {
    sys: &'sys dyn Sys,
    address: RemoteAddress,
    endpoint: Option<String>,
    region: String,
    credentials: Option<Credentials>,
}

impl<'sys> Remote<'sys> {
    /// The variable that turns the remote store off for one process when it
    /// is `off`.
    pub const VARIABLE: &'static str = "UREPO_STORE_REMOTE";

    /// Whether the caller's [`Remote::VARIABLE`] is `off`. Unset and empty
    /// leave the remote store on.
    ///
    /// # Errors
    ///
    /// [`StoreError::RemoteSetting`] when it holds anything else.
    pub(crate) fn turned_off(sys: &dyn Sys) -> Result<bool, StoreError> {
        match sys.variable(Self::VARIABLE).as_deref() {
            None | Some("") => Ok(false),
            Some("off") => Ok(true),
            Some(value) => Err(StoreError::RemoteSetting {
                name: Self::VARIABLE.to_owned(),
                value: value.to_owned(),
                reason: "it is `off`, or unset".to_owned(),
            }),
        }
    }

    /// The bucket at `address`, such as `s3://acme-urepo` or
    /// `s3://acme-urepo/ci`, with the settings in the caller's variables.
    ///
    /// # Errors
    ///
    /// When `address` is not an `s3://` address of a bucket.
    pub fn from_variables(sys: &'sys dyn Sys, address: &str) -> Result<Self, StoreError> {
        let present = |name: &str| sys.variable(name).filter(|value| !value.is_empty());
        Ok(Self {
            sys,
            address: RemoteAddress::parse(address)?,
            endpoint: present("UREPO_STORE_ENDPOINT").or_else(|| present("AWS_ENDPOINT_URL")),
            region: present("UREPO_STORE_REGION")
                .or_else(|| present("AWS_REGION"))
                .or_else(|| present("AWS_DEFAULT_REGION"))
                .unwrap_or_else(|| DEFAULT_REGION.to_owned()),
            credentials: Credentials::from_variables(sys),
        })
    }

    /// The address as `[store] remote` writes it.
    #[must_use]
    pub fn address(&self) -> String {
        self.address.to_string()
    }

    /// The objects of the store, `trusted/v1/...` inside the bucket's folder.
    #[must_use]
    pub fn objects(&self) -> impl Objects + '_ {
        self.trusted()
    }

    /// The concrete remote object view, for internal operations beyond
    /// [`Objects`] such as probing and replacing.
    pub(crate) fn trusted(&self) -> RemoteObjects<'_> {
        RemoteObjects::new(self)
    }

    /// Whether the caller set credentials, so that calls are signed.
    pub(crate) const fn signs(&self) -> bool {
        self.credentials.is_some()
    }

    /// The folder inside the bucket that holds `trusted`, or empty.
    pub(crate) fn folder(&self) -> &str {
        &self.address.folder
    }

    /// Asks the bucket for the first object under `trusted`, to learn
    /// whether it answers and lets these credentials read there.
    ///
    /// # Errors
    ///
    /// When the call gets no answer or is refused.
    pub(crate) async fn answers(&self) -> Result<(), StoreError> {
        self.trusted().probe().await
    }

    /// Sends `call` and returns the answer, whatever its status, once it is
    /// one that retrying cannot change.
    pub(crate) async fn send(&self, call: &Call<'_>) -> Result<Response, StoreError> {
        let request = self.request(call);
        let mut last = StoreError::Remote {
            address: self.address(),
            action: self.action(call),
            reason: "no attempt was made".to_owned(),
        };
        for attempt in 0..ATTEMPTS {
            if attempt > 0 {
                self.sys.sleep(BACKOFF * 2_u32.pow(attempt - 1)).await;
            }
            let exchange = self.sys.http(request.clone());
            let timeout = self.sys.sleep(TIMEOUT);
            last = match future::select(exchange, timeout).await {
                Either::Left((Ok(response), _)) if !is_transient(response.status) => {
                    return Ok(response);
                }
                Either::Left((Ok(response), _)) => {
                    self.failure(call, &format!("answered {}", response.status))
                }
                Either::Left((Err(error), _)) => StoreError::Sys(error),
                Either::Right(_) => self.failure(call, "did not answer in time"),
            };
        }
        Err(last)
    }

    /// The error for a call that got `reason`.
    pub(crate) fn failure(&self, call: &Call<'_>, reason: &str) -> StoreError {
        StoreError::Remote {
            address: self.address(),
            action: self.action(call),
            reason: reason.to_owned(),
        }
    }

    fn action(&self, call: &Call<'_>) -> String {
        format!("{} {}", call.method.as_str().to_lowercase(), call.key)
            .trim_end()
            .to_owned()
    }

    /// The request for `call`, signed when the caller has a key.
    fn request(&self, call: &Call<'_>) -> Request {
        let (origin, host, path) = self.locate(call.key);
        let mut url = format!("{origin}{}", urepo_sys::percent_encode_path(&path));
        if !call.query.is_empty() {
            let pairs: Vec<String> = call
                .query
                .iter()
                .map(|(name, value)| {
                    format!(
                        "{}={}",
                        urepo_sys::percent_encode(name),
                        urepo_sys::percent_encode(value)
                    )
                })
                .collect();
            url.push('?');
            url.push_str(&pairs.join("&"));
        }
        let mut headers = Vec::new();
        if call.condition == Condition::Absent {
            headers.push(("if-none-match".to_owned(), "*".to_owned()));
        }
        if let Some(credentials) = &self.credentials {
            let payload_hash = signature::sha256_hex(call.body);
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
                method: call.method.as_str(),
                path: &urepo_sys::percent_encode_path(&path),
                query: call.query,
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
            method: call.method,
            url,
            headers,
            body: call.body.to_vec(),
        }
    }

    /// The scheme and host to send to, the host as a request names it, and
    /// the path, not yet encoded.
    fn locate(&self, key: &str) -> (String, String, String) {
        let bucket = &self.address.bucket;
        let path_style = |origin: &str| {
            let host = origin.split_once("://").map_or(origin, |(_, rest)| rest);
            let host = host.split('/').next().unwrap_or(host);
            let path = if key.is_empty() {
                format!("/{bucket}")
            } else {
                format!("/{bucket}/{key}")
            };
            (origin.to_owned(), host.to_owned(), path)
        };
        if let Some(endpoint) = &self.endpoint {
            return path_style(endpoint.trim_end_matches('/'));
        }
        let region = &self.region;
        if bucket.contains('.') {
            // A dot in the bucket's name breaks the certificate of its host.
            return path_style(&format!("https://s3.{region}.amazonaws.com"));
        }
        let host = format!("{bucket}.s3.{region}.amazonaws.com");
        (format!("https://{host}"), host, format!("/{key}"))
    }
}

/// Whether sending the call again can get another answer: the service
/// failed, or two conditional writes of one key met.
const fn is_transient(status: u16) -> bool {
    status >= 500 || status == 409
}
