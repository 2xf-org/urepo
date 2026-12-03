//! A tool as a task's key names it.

use std::collections::BTreeMap;
use std::fmt::{self, Display};

use serde::{Serialize, Serializer};

use crate::model::{Checksum, Version};

/// One tool a project resolves: its version and the checksum of its archive.
///
/// A host task's key holds the archive of its own platform, written
/// `<version>+<checksum>`, such as `3.13.2+sha256:41c0...`. A task with
/// `platform = "any"` has one key on every platform, so its key
/// holds every archive the lock file records for the version, sorted by
/// platform and joined by commas, each as `<platform>=<checksum>`:
/// `3.13.2+linux-x86_64=sha256:41c0...,macos-aarch64=sha256:9e2a...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolPin {
    /// The pin of a host task.
    Host {
        /// The exact version.
        version: Version,
        /// The checksum of the archive the lock file records for this platform.
        hash: Checksum,
    },
    /// The pin of a task with `platform = "any"`.
    Any {
        /// The exact version.
        version: Version,
        /// The hash of every archive the lock file records for the version,
        /// by platform, such as `linux-x86_64`.
        hashes: BTreeMap<String, Checksum>,
    },
}

/// Writes the text form [`ToolPin`] describes.
impl Display for ToolPin {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Host { version, hash } => write!(formatter, "{version}+{hash}"),
            Self::Any { version, hashes } => {
                let archives: Vec<String> = hashes
                    .iter()
                    .map(|(platform, hash)| format!("{platform}={hash}"))
                    .collect();
                write!(formatter, "{version}+{}", archives.join(","))
            }
        }
    }
}

impl Serialize for ToolPin {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hash(digit: &str) -> Checksum {
        format!("sha256:{}", digit.repeat(64))
            .parse()
            .expect("a valid hash")
    }

    #[test]
    fn a_host_pin_is_one_archive_and_an_any_pin_every_archive_by_platform() {
        let version: Version = "3.13.2".parse().expect("a version");
        let host = ToolPin::Host {
            version: version.clone(),
            hash: hash("1"),
        };
        assert_eq!(host.to_string(), format!("3.13.2+{}", hash("1")));
        let any = ToolPin::Any {
            version,
            hashes: BTreeMap::from([
                ("macos-aarch64".to_owned(), hash("2")),
                ("linux-x86_64".to_owned(), hash("1")),
            ]),
        };
        assert_eq!(
            any.to_string(),
            format!(
                "3.13.2+linux-x86_64={},macos-aarch64={}",
                hash("1"),
                hash("2")
            )
        );
    }
}
