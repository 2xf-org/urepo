//! The lock file, `.urepo/urepo.lock`: what the workspace's pins resolved to.
//!
//! `urepo` writes the file and nobody edits it by hand. Its form is:
//!
//! ```toml
//! v = 1
//!
//! [tools.node."24.18.0".linux-x86_64]
//! url = "https://nodejs.org/dist/v24.18.0/node-v24.18.0-linux-x64.tar.gz"
//! hash = "sha256:<64 hexadecimal digits>"
//!
//! [tools.python."3.13.2".linux-x86_64]
//! url = "https://github.com/astral-sh/python-build-standalone/releases/download/20250212/..."
//! tag = "20250212"
//! hash = "sha256:<64 hexadecimal digits>"
//! ```
//!
//! Each `[tools.<tool>.<version>.<platform>]` records the address and the
//! SHA-256 checksum of the archive that `urepo tool lock` found, which every
//! installation verifies, and for a tool addressed by a release tag, the tag.
//! A platform is written as [`Platform`] prints it, such as `linux-x86_64`.

use toml_edit::{DocumentMut, Item, Table, value};
use urepo_sys::Platform;

use crate::config::problem::{Problem, ProblemKind};
use crate::config::reader::{Reader, Section};
use crate::model::{Checksum, Hash, NameError, ToolName, Version};

/// The version of the lock file's form.
const LOCK_VERSION: u32 = 1;
const TOP_KEYS: [&str; 2] = ["v", "tools"];
const ARCHIVE_KEYS: [&str; 3] = ["url", "tag", "hash"];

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
    /// Where the archive is downloaded from.
    pub url: String,
    /// The release tag the address names, for a tool addressed by one.
    pub tag: Option<String>,
    /// The checksum of the archive.
    pub hash: Checksum,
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

/// Reads `[tools.<tool>.<version>.<platform>]`. BLAKE3 checksums, which an
/// older urepo wrote, are one problem for the whole file.
fn read_archives(reader: &mut Reader<'_>, tools: &Section<'_>) -> Vec<LockedArchive> {
    let mut archives = Vec::new();
    let mut older = None;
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
                let tag = reader.string(&archive, "tag");
                let hash = match reader.item(&archive, "hash").and_then(Item::as_str) {
                    Some(text) if text.starts_with(Hash::PREFIX) => {
                        older.get_or_insert(reader.key_line(&archive, "hash"));
                        continue;
                    }
                    _ => reader.parsed(&archive, "hash"),
                };
                let hash = reader.require(&archive, "hash", hash);
                if let (Some(tool), Some(version), Some(platform), Some(url), Some(hash)) =
                    (tool.clone(), version.clone(), platform, url, hash)
                {
                    archives.push(LockedArchive {
                        tool,
                        version,
                        platform,
                        url,
                        tag,
                        hash,
                    });
                }
            }
        }
    }
    if let Some(line) = older {
        reader.report(line, ProblemKind::OlderLock);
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
            if let Some(tag) = &archive.tag {
                table["tag"] = value(tag.as_str());
            }
            table["hash"] = value(archive.hash.to_string());
            version[&archive.platform.to_string()] = Item::Table(table);
        }
        document.to_string()
    }
}
