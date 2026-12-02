//! The objects of one prefix of the remote store.

use urepo_sys::{BoxFuture, Created, Method};

use crate::store::objects::{ObjectEntry, Objects};
use crate::store::remote::list_page::ListPage;
use crate::store::remote::remote::{Call, Condition, Remote};
use crate::store::remote::remote_prefix::RemotePrefix;
use crate::store::store_error::StoreError;

/// The objects of the store under one prefix of a bucket, named as on a disk:
/// `v1/records/7d/7d19....json` is the key `trusted/v1/records/7d/7d19....json`.
///
/// A write is conditional: the object is uploaded with `If-None-Match: *`, so
/// the first writer of a name wins and a later writer changes nothing, and
/// the answer `412` means that someone else wrote it. A write the bucket
/// refuses is an error that names the prefix, never a skipped write.
pub(crate) struct RemoteObjects<'remote> {
    remote: &'remote Remote<'remote>,
    prefix: RemotePrefix,
    /// The key of the prefix, ending in `/`: `ci/trusted/` for the folder
    /// `ci`.
    base: String,
}

impl<'remote> RemoteObjects<'remote> {
    pub(crate) fn new(remote: &'remote Remote<'remote>, prefix: RemotePrefix) -> Self {
        let base = match remote.folder() {
            "" => format!("{prefix}/"),
            folder => format!("{folder}/{prefix}/"),
        };
        Self {
            remote,
            prefix,
            base,
        }
    }

    /// Writes the object `name` in place of the one there, to repair a record
    /// whose blob is gone, which a conditional write would leave as it is.
    ///
    /// # Errors
    ///
    /// When the call fails or the bucket refuses the write.
    pub(crate) async fn replace(&self, name: &str, bytes: &[u8]) -> Result<(), StoreError> {
        let key = format!("{}{name}", self.base);
        let call = Call {
            method: Method::Put,
            key: &key,
            query: &[],
            body: bytes,
            condition: Condition::Unconditional,
        };
        let response = self.remote.send(&call).await?;
        match response.status {
            200 | 204 => Ok(()),
            403 => Err(self.refused()),
            status => Err(self.remote.failure(&call, &format!("answered {status}"))),
        }
    }

    /// Removes the object `name`, which is also done when there is none.
    ///
    /// # Errors
    ///
    /// When the call fails or the bucket refuses the delete.
    pub(crate) async fn delete(&self, name: &str) -> Result<(), StoreError> {
        let key = format!("{}{name}", self.base);
        let call = Call {
            method: Method::Delete,
            key: &key,
            query: &[],
            body: &[],
            condition: Condition::Unconditional,
        };
        let response = self.remote.send(&call).await?;
        match response.status {
            200 | 204 | 404 => Ok(()),
            403 => Err(self.refused()),
            status => Err(self.remote.failure(&call, &format!("answered {status}"))),
        }
    }

    /// Lists at most one object, which shows that the bucket answers and that
    /// these credentials may list here.
    pub(crate) async fn probe(&self) -> Result<(), StoreError> {
        self.page(&self.base, "1", None).await.map(|_| ())
    }

    /// A refusal of a write: the caller's fault when it set no credentials,
    /// the credentials' when it did.
    fn refused(&self) -> StoreError {
        let address = self.remote.address();
        let prefix = self.prefix.to_string();
        if self.remote.signs() {
            StoreError::RemoteRefused { address, prefix }
        } else {
            StoreError::NoCredentials { address, prefix }
        }
    }

    /// One page of the keys that start with `prefix`.
    async fn page(
        &self,
        prefix: &str,
        limit: &str,
        token: Option<&str>,
    ) -> Result<ListPage, StoreError> {
        let mut query = vec![("list-type", "2"), ("max-keys", limit), ("prefix", prefix)];
        if let Some(token) = token {
            query.push(("continuation-token", token));
        }
        let call = Call {
            method: Method::Get,
            key: "",
            query: &query,
            body: &[],
            condition: Condition::Unconditional,
        };
        let response = self.remote.send(&call).await?;
        if response.status != 200 {
            return Err(self
                .remote
                .failure(&call, &format!("answered {}", response.status)));
        }
        ListPage::parse(&String::from_utf8_lossy(&response.body)).ok_or_else(|| {
            self.remote
                .failure(&call, "answered with something that is not a listing")
        })
    }
}

impl Objects for RemoteObjects<'_> {
    fn get<'call>(
        &'call self,
        name: &'call str,
    ) -> BoxFuture<'call, Result<Option<Vec<u8>>, StoreError>> {
        Box::pin(async move {
            let key = format!("{}{name}", self.base);
            let call = Call {
                method: Method::Get,
                key: &key,
                query: &[],
                body: &[],
                condition: Condition::Unconditional,
            };
            let response = self.remote.send(&call).await?;
            match response.status {
                200 => Ok(Some(response.body)),
                404 => Ok(None),
                status => Err(self.remote.failure(&call, &format!("answered {status}"))),
            }
        })
    }

    fn exists<'call>(&'call self, name: &'call str) -> BoxFuture<'call, Result<bool, StoreError>> {
        Box::pin(async move {
            let key = format!("{}{name}", self.base);
            let call = Call {
                method: Method::Head,
                key: &key,
                query: &[],
                body: &[],
                condition: Condition::Unconditional,
            };
            let response = self.remote.send(&call).await?;
            match response.status {
                200 => Ok(true),
                404 => Ok(false),
                status => Err(self.remote.failure(&call, &format!("answered {status}"))),
            }
        })
    }

    fn put_if_absent<'call>(
        &'call self,
        name: &'call str,
        bytes: &'call [u8],
    ) -> BoxFuture<'call, Result<Created, StoreError>> {
        Box::pin(async move {
            let key = format!("{}{name}", self.base);
            let call = Call {
                method: Method::Put,
                key: &key,
                query: &[],
                body: bytes,
                condition: Condition::Absent,
            };
            let response = self.remote.send(&call).await?;
            match response.status {
                200 | 204 => Ok(Created::New),
                412 => Ok(Created::Existed),
                403 => Err(self.refused()),
                status => Err(self.remote.failure(&call, &format!("answered {status}"))),
            }
        })
    }

    fn list<'call>(
        &'call self,
        prefix: &'call str,
    ) -> BoxFuture<'call, Result<Vec<ObjectEntry>, StoreError>> {
        Box::pin(async move {
            let wanted = format!("{}{prefix}", self.base);
            let mut found = Vec::new();
            let mut token: Option<String> = None;
            loop {
                let page = self.page(&wanted, "1000", token.as_deref()).await?;
                for entry in page.entries {
                    if let Some(name) = entry.name.strip_prefix(&self.base) {
                        found.push(ObjectEntry {
                            name: name.to_owned(),
                            ..entry
                        });
                    }
                }
                match page.next {
                    Some(next) => token = Some(next),
                    None => break,
                }
            }
            found.sort_by(|left, right| left.name.cmp(&right.name));
            Ok(found)
        })
    }
}
