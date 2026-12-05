//! The address of the bucket, `s3://bucket` with an optional folder.

use std::fmt::{self, Display};

use urepo_api::ExtensionError;

/// Where the bucket is: its name, and the folder inside it that urepo uses.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Address {
    pub(crate) bucket: String,
    /// The folder inside the bucket, without a leading or trailing `/`, or
    /// empty.
    pub(crate) folder: String,
}

impl Address {
    /// Reads `s3://bucket` or `s3://bucket/folder`.
    ///
    /// # Errors
    ///
    /// When `text` is not such an address, with the fix.
    pub(crate) fn parse(text: &str) -> Result<Self, ExtensionError> {
        let refuse = |reason: &str| {
            ExtensionError::new(format!(
                "bucket = {text:?} in [cache] is not a bucket: {reason}\n  fix: write bucket = \"s3://<bucket>\" in [cache] of urepo.toml"
            ))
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
            return Err(refuse(
                "the name of a bucket has 3 to 63 small letters, digits, dots, and dashes",
            ));
        }
        let folder = folder.trim_matches('/');
        if !folder.is_empty()
            && folder
                .split('/')
                .any(|part| matches!(part, "" | "." | ".."))
        {
            return Err(refuse("a name of its folder is empty, . or .."));
        }
        Ok(Self {
            bucket: bucket.to_owned(),
            folder: folder.to_owned(),
        })
    }
}

impl Display for Address {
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
        let plain = Address::parse("s3://acme-cache").unwrap();
        assert_eq!(
            (plain.bucket.as_str(), plain.folder.as_str()),
            ("acme-cache", "")
        );
        let nested = Address::parse("s3://acme-cache/ci/urepo/").unwrap();
        assert_eq!(nested.folder, "ci/urepo");
        assert_eq!(nested.to_string(), "s3://acme-cache/ci/urepo");
        assert_eq!(plain.to_string(), "s3://acme-cache");
    }

    #[test]
    fn a_bad_address_names_the_value_and_the_fix() {
        for text in [
            "https://bucket.example",
            "s3://",
            "s3://UPPER",
            "s3://bu/a//b",
            "s3://bucket/../x",
            "bucket",
        ] {
            let error = Address::parse(text).unwrap_err().to_string();
            assert!(error.contains(text) && error.contains("fix:"), "{error}");
        }
    }
}
