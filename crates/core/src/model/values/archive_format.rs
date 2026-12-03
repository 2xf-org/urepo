//! How a tool's archive is packed.

use std::str::FromStr;

use serde::Deserialize;

use crate::model::NameError;

/// How an archive is packed.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
pub enum ArchiveFormat {
    /// A tar archive compressed with gzip.
    #[serde(rename = "tar.gz")]
    TarGz,
    /// A zip archive.
    #[serde(rename = "zip")]
    Zip,
}

impl ArchiveFormat {
    /// The format as an address ends: `tar.gz` or `zip`.
    #[must_use]
    pub const fn extension(self) -> &'static str {
        match self {
            Self::TarGz => "tar.gz",
            Self::Zip => "zip",
        }
    }
}

impl FromStr for ArchiveFormat {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        match text {
            "tar.gz" => Ok(Self::TarGz),
            "zip" => Ok(Self::Zip),
            _ => Err(NameError::new(
                text,
                "archive format",
                "it is `tar.gz` or `zip`",
            )),
        }
    }
}
