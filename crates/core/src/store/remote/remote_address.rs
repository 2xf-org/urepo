//! The address of the remote store, `s3://bucket` with an optional key
//! prefix.

use std::fmt::{self, Display};

use crate::store::store_error::StoreError;

/// Where the remote store is: a bucket, and the folder inside it that holds
/// `trusted` and `pr`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RemoteAddress {
    pub(crate) bucket: String,
    /// The folder inside the bucket, without a leading or trailing `/`, or
    /// empty.
    pub(crate) folder: String,
}

impl RemoteAddress {
    /// Reads `s3://bucket` or `s3://bucket/folder`.
    pub(crate) fn parse(text: &str) -> Result<Self, StoreError> {
        let refuse = |reason: &str| StoreError::RemoteSetting {
            name: "[store] remote".to_owned(),
            value: text.to_owned(),
            reason: reason.to_owned(),
        };
        let rest = text
            .strip_prefix("s3://")
            .ok_or_else(|| refuse("an address starts with s3://"))?;
        let (bucket, folder) = rest.split_once('/').unwrap_or((rest, ""));
        let valid = (3..=63).contains(&bucket.len())
            && bucket.bytes().all(|byte| {
                byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-.".contains(&byte)
            });
        if !valid {
            return Err(refuse("the bucket is not a bucket name"));
        }
        let folder = folder.trim_matches('/');
        if folder.split('/').any(str::is_empty) && !folder.is_empty() {
            return Err(refuse("the key prefix has an empty part"));
        }
        Ok(Self {
            bucket: bucket.to_owned(),
            folder: folder.to_owned(),
        })
    }
}

impl Display for RemoteAddress {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.folder.is_empty() {
            write!(formatter, "s3://{}", self.bucket)
        } else {
            write!(formatter, "s3://{}/{}", self.bucket, self.folder)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_has_a_bucket_and_an_optional_folder() {
        let plain = RemoteAddress::parse("s3://acme-urepo").unwrap();
        assert_eq!(
            (plain.bucket.as_str(), plain.folder.as_str()),
            ("acme-urepo", "")
        );
        let nested = RemoteAddress::parse("s3://acme-urepo/ci/store/").unwrap();
        assert_eq!(nested.folder, "ci/store");
        assert_eq!(nested.to_string(), "s3://acme-urepo/ci/store");
        assert_eq!(plain.to_string(), "s3://acme-urepo");
    }

    #[test]
    fn a_bad_address_names_the_key_and_the_value() {
        for text in [
            "https://bucket.example",
            "s3://",
            "s3://UPPER",
            "s3://bu/a//b",
            "bucket",
        ] {
            let error = RemoteAddress::parse(text).unwrap_err().to_string();
            assert!(
                error.contains("[store] remote") && error.contains(text),
                "{error}"
            );
        }
    }
}
