//! The lock file, `.urepo/urepo.lock`: what the workspace's pins resolved to.
//!
//! `urepo` writes the file and nobody edits it by hand. Its form is:
//!
//! ```toml
//! v = 1
//!
//! [urepo]
//! version = "202612.3.7"
//!
//! [urepo.checksums]
//! linux-x86_64 = "sha256:<64 hexadecimal digits>"
//! macos-aarch64 = "sha256:<64 hexadecimal digits>"
//!
//! [tools.node."24.18.0".linux-x86_64]
//! url = "https://nodejs.org/dist/v24.18.0/node-v24.18.0-linux-x64.tar.xz"
//! hash = "b3:<64 hexadecimal digits>"
//! ```
//!
//! `[urepo]` pins the release of `urepo` that the `urepo` script at the root of
//! the repository downloads, with the checksum of its archive per platform;
//! the script checks it with `sha256sum`, so these checksums are SHA-256.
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
const TOP_KEYS: [&str; 3] = ["v", "urepo", "tools"];
const UREPO_KEYS: [&str; 2] = ["version", "checksums"];
const ARCHIVE_KEYS: [&str; 2] = ["url", "hash"];

/// The contents of `urepo.lock`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LockFile {
    /// The pinned release of `urepo`, once it is resolved.
    pub urepo: Option<LockedUrepo>,
    /// Every resolved archive of a tool, sorted by tool, version and platform.
    pub archives: Vec<LockedArchive>,
}

/// The release of `urepo` the workspace pins.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LockedUrepo {
    /// Its version, equal to `urepo` of `[workspace]`.
    pub version: Version,
    /// The checksum of its archive on each platform.
    pub checksums: Vec<PlatformChecksum>,
}

/// The checksum of an archive for one platform.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlatformChecksum {
    /// The platform.
    pub platform: Platform,
    /// The checksum.
    pub checksum: Checksum,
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

/// The hash of a file the lock records: SHA-256 for the archives of `urepo`
/// itself, which the `urepo` script checks with `sha256sum`, and BLAKE3 for the
/// archives of tools.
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
        let urepo = reader
            .section(&top, "urepo")
            .and_then(|section| read_urepo(&mut reader, &section));
        let archives = match reader.section(&top, "tools") {
            Some(tools) => read_archives(&mut reader, &tools),
            None => Vec::new(),
        };
        reader.finish(Some(Self { urepo, archives }))
    }
}

/// Reads `[urepo]`.
fn read_urepo(reader: &mut Reader<'_>, section: &Section<'_>) -> Option<LockedUrepo> {
    reader.known_keys(section, &UREPO_KEYS);
    let version = reader.parsed(section, "version");
    let version = reader.require(section, "version", version);
    let mut checksums = Vec::new();
    if let Some(table) = reader.section(section, "checksums") {
        for (key, _) in table.table.iter() {
            let platform = match key.parse::<Platform>() {
                Ok(platform) => Some(platform),
                Err(error) => {
                    reader.invalid(
                        &table,
                        key,
                        NameError::new(key, "platform", error.to_string()).to_string(),
                    );
                    None
                }
            };
            let checksum = reader.parsed(&table, key);
            if let (Some(platform), Some(checksum)) = (platform, checksum) {
                checksums.push(PlatformChecksum { platform, checksum });
            }
        }
    }
    Some(LockedUrepo {
        version: version?,
        checksums,
    })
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
        if let Some(urepo) = &self.urepo {
            let mut table = Table::new();
            table["version"] = value(urepo.version.as_str());
            let mut checksums = Table::new();
            let mut sorted: Vec<&PlatformChecksum> = urepo.checksums.iter().collect();
            sorted.sort_by_key(|checksum| checksum.platform.to_string());
            for checksum in sorted {
                checksums[&checksum.platform.to_string()] = value(checksum.checksum.to_string());
            }
            table["checksums"] = Item::Table(checksums);
            document["urepo"] = Item::Table(table);
        }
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
