//! The lock file, `.urepo/urepo.lock`: what the workspace's pins resolved to.
//!
//! `urepo` writes the file and nobody edits it by hand. Its form is:
//!
//! ```toml
//! v = 1
//!
//! [tools.node."24.18.0".linux-x86_64]
//! url = "https://nodejs.org/dist/v24.18.0/node-v24.18.0-linux-x64.tar.xz"
//! hash = "b3:<64 hexadecimal digits>"
//! ```
//!
//! Each `[tools.<tool>.<version>.<platform>]` records the address and the
//! BLAKE3 hash of the archive that `urepo tool lock`, or the first
//! installation on that platform, downloaded, which later installations
//! verify. A platform is written as [`Platform`] prints it,
//! such as `linux-x86_64`. A hash is `sha256:` or `b3:` (BLAKE3) followed by
//! 64 lowercase hexadecimal digits.

use std::fmt::{self, Display};
use std::str::FromStr;

use toml_edit::{DocumentMut, Item, Table, value};
use urepo_sys::Platform;

use crate::config::problem::Problem;
use crate::config::reader::{Reader, Section};
use crate::model::{Hash, NameError, ToolName, Version};

/// The version of the lock file's form.
const LOCK_VERSION: u32 = 1;
const TOP_KEYS: [&str; 2] = ["v", "tools"];
const ARCHIVE_KEYS: [&str; 2] = ["url", "hash"];

/// The contents of `urepo.lock`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockFile {
    /// Every resolved archive of a tool, sorted by tool, version and platform.
    pub archives: Vec<LockedArchive>,
}

/// One archive of one version of a tool for one platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedArchive {
    /// The tool.
    pub tool: ToolName,
    /// Its version.
    pub version: Version,
    /// The platform the archive is for.
    pub platform: Platform,
    /// Where the archive was downloaded from.
    pub url: String,
    /// The hash of the archive.
    pub hash: Checksum,
}

/// The hash of an archive the lock records.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Checksum {
    /// `sha256:<hex>`.
    Sha256 {
        /// The digest, as 64 lowercase hexadecimal digits.
        hex: String,
    },
    /// `b3:<hex>`.
    Blake3(Hash),
}

impl FromStr for Checksum {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let refuse = || {
            NameError::new(
                text,
                "checksum",
                "it is `sha256:` or `b3:` and 64 lowercase hexadecimal digits",
            )
        };
        if text.starts_with(Hash::PREFIX) {
            return text.parse().map(Self::Blake3).map_err(|_| refuse());
        }
        let hex = text.strip_prefix("sha256:").ok_or_else(refuse)?;
        if hex.len() != 64
            || !hex
                .chars()
                .all(|character| matches!(character, '0'..='9' | 'a'..='f'))
        {
            return Err(refuse());
        }
        Ok(Self::Sha256 {
            hex: hex.to_owned(),
        })
    }
}

impl Display for Checksum {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sha256 { hex } => write!(formatter, "sha256:{hex}"),
            Self::Blake3(hash) => hash.fmt(formatter),
        }
    }
}

impl LockFile {
    /// The file's path, relative to the workspace root.
    pub const PATH: &'static str = ".urepo/urepo.lock";

    /// The archive of `version` of `tool` for `platform`, when it is locked.
    #[must_use]
    pub fn archive(
        &self,
        tool: &ToolName,
        version: &Version,
        platform: Platform,
    ) -> Option<&LockedArchive> {
        self.archives.iter().find(|archive| {
            archive.tool == *tool && archive.version == *version && archive.platform == platform
        })
    }

    /// Reads a lock file.
    ///
    /// # Errors
    ///
    /// Every problem of the file, when it has any.
    pub fn parse(source: &str) -> Result<Self, Vec<Problem>> {
        let mut reader = Reader::new(source);
        let Some(document) = reader.document() else {
            return Err(reader.into_problems());
        };
        let top = Reader::top(&document);
        reader.known_keys(&top, &TOP_KEYS);
        let version = reader.integer(&top, "v", 0);
        if let Some(version) = reader.require(&top, "v", version)
            && version != LOCK_VERSION
        {
            reader.invalid(
                &top,
                "v",
                format!("this urepo reads lock files of version {LOCK_VERSION}, not {version}"),
            );
        }
        let archives = match reader.section(&top, "tools") {
            Some(tools) => read_archives(&mut reader, &tools),
            None => Vec::new(),
        };
        reader.finish(Some(Self { archives }))
    }
}

/// Reads `[tools.<tool>.<version>.<platform>]`.
fn read_archives(reader: &mut Reader<'_>, tools: &Section<'_>) -> Vec<LockedArchive> {
    let mut archives = Vec::new();
    for (tool, versions) in reader.children(tools) {
        let tool: Option<ToolName> = reader.parse_text(tools, tool, tool);
        for (version, platforms) in reader.children(&versions) {
            let version: Option<Version> = reader.parse_text(&versions, version, version);
            for (platform, archive) in reader.children(&platforms) {
                let platform = match platform.parse::<Platform>() {
                    Ok(parsed) => Some(parsed),
                    Err(error) => {
                        reader.invalid(
                            &platforms,
                            platform,
                            NameError::new(platform, "platform", error.to_string()).to_string(),
                        );
                        None
                    }
                };
                reader.known_keys(&archive, &ARCHIVE_KEYS);
                let url = reader.string(&archive, "url");
                let url = reader.require(&archive, "url", url);
                let hash = reader.parsed(&archive, "hash");
                let hash = reader.require(&archive, "hash", hash);
                if let (Some(tool), Some(version), Some(platform), Some(url), Some(hash)) =
                    (tool.clone(), version.clone(), platform, url, hash)
                {
                    archives.push(LockedArchive {
                        tool,
                        version,
                        platform,
                        url,
                        hash,
                    });
                }
            }
        }
    }
    archives
}

/// Writes `table` into `parent` at `key` as a table without a header of its
/// own, so that only the innermost tables print one.
fn implicit_table<'table>(parent: &'table mut Table, key: &str) -> &'table mut Table {
    let item = parent.entry(key).or_insert_with(|| {
        let mut table = Table::new();
        table.set_implicit(true);
        Item::Table(table)
    });
    item.as_table_mut()
        .expect("the lock file writes only tables here")
}

impl LockFile {
    /// The file's text, with tools, versions and platforms sorted.
    #[must_use]
    pub fn to_toml(&self) -> String {
        let mut document = DocumentMut::new();
        document["v"] = value(i64::from(LOCK_VERSION));
        let mut archives: Vec<&LockedArchive> = self.archives.iter().collect();
        archives.sort_by_key(|archive| {
            (
                archive.tool.clone(),
                archive.version.clone(),
                archive.platform.to_string(),
            )
        });
        for archive in archives {
            let tools = implicit_table(document.as_table_mut(), "tools");
            let tool = implicit_table(tools, archive.tool.as_str());
            let version = implicit_table(tool, archive.version.as_str());
            let mut table = Table::new();
            table["url"] = value(archive.url.as_str());
            table["hash"] = value(archive.hash.to_string());
            version[&archive.platform.to_string()] = Item::Table(table);
        }
        document.to_string()
    }
}
