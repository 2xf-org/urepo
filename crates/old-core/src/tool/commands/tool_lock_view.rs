//! Locking the tools of a workspace for every platform: `urepo tool lock`,
//! the one command that writes `.urepo/urepo.lock`.
//!
//! For each tool the workspace pins, the archive of every platform its catalog
//! entry or tool file defines is recorded with its address and SHA-256
//! checksum, read from the checksum file the vendor publishes, or for a tool
//! without one, from the downloaded archive. A tool addressed by a release
//! tag keeps the tag the lock records, or takes the newest tag that holds the
//! version. Nothing is unpacked. An entry that already holds the catalog's
//! address is kept without a download, and an entry no pin resolves is
//! dropped, so the lock holds exactly the workspace's pins. A lock file this
//! `urepo` cannot read, such as one with the checksums of an older `urepo`,
//! counts as empty and is replaced whole.

use std::collections::{BTreeMap, BTreeSet};

use futures::StreamExt as _;
use futures::stream;
use serde::Serialize;
use urepo_sys::{Platform, Sys};

use crate::config::{Configuration, LockFile, LockedArchive};
use crate::error::{Error, Exits};
use crate::model::{Checksum, DryRun, Project, ToolName, Version, Workspace};
use crate::tool::archive;
use crate::tool::catalog::Catalog;
use crate::tool::lock_store;
use crate::tool::tool_error::ToolError;
use crate::tool::vendor;

/// How many files download at once; each stays in memory until it is read.
const DOWNLOADS: usize = 4;

/// What happened to one archive of the lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LockOutcome {
    /// Its address and checksum were recorded.
    Locked,
    /// The lock held it at the catalog's address already.
    AlreadyLocked,
    /// A dry run: its address and checksum would be recorded.
    WouldLock,
    /// No pin of the workspace resolves it, so its entry was removed.
    Dropped,
    /// A dry run: no pin of the workspace resolves it, so its entry would be
    /// removed.
    WouldDrop,
}

/// One archive of one version of a tool for one platform.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct LockEntry {
    /// The tool.
    pub tool: ToolName,
    /// Its version.
    pub version: Version,
    /// The platform, such as `linux-x86_64`.
    pub platform: String,
    /// What happened.
    pub outcome: LockOutcome,
    /// The address of the archive.
    pub url: String,
    /// The checksum of the archive; `None` when a dry run has not read it.
    pub hash: Option<Checksum>,
}

/// The view of `urepo tool lock`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolLockView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether anything was changed.
    pub dry_run: DryRun,
    /// Every archive of every tool the workspace pins, and every entry
    /// dropped, sorted by tool, version and platform.
    pub tools: Vec<LockEntry>,
    /// When the workspace pins no tool, the line text prints instead of the
    /// table, and `null` otherwise.
    pub empty: Option<String>,
}

/// One archive the lock must hold.
struct Wanted<'pin> {
    tool: &'pin ToolName,
    version: &'pin Version,
    platform: Platform,
    url: String,
    tag: Option<String>,
    checksums: Option<String>,
}

impl Wanted<'_> {
    fn holds(&self, archive: &LockedArchive) -> bool {
        archive.tool == *self.tool
            && archive.version == *self.version
            && archive.platform == self.platform
    }
}

/// Records in the lock file the archive of every platform of every tool that
/// the root's `[tools]` table and `projects` pin, and drops every other
/// archive. Up to four files download together.
///
/// # Errors
///
/// When the catalog cannot address a tool, before any download; otherwise
/// the first failure, in the order of the tools and their archives. The
/// other archives finish first, and those that were read are recorded.
pub async fn lock(
    sys: &dyn Sys,
    workspace: &Workspace,
    projects: &[&Project],
    catalog: &Catalog,
    dry_run: DryRun,
) -> Result<ToolLockView, Error> {
    let mut pins: BTreeSet<(ToolName, Version)> = workspace.tools.clone().into_iter().collect();
    for project in projects {
        pins.extend(workspace.tools_of(project));
    }
    let read = Configuration::read_lock_to_replace(sys, &workspace.folder)?;
    let unreadable = read.is_none();
    let lock = read.unwrap_or_default();
    let mut failure: Option<ToolError> = None;
    let mut texts: BTreeMap<String, Result<String, ToolError>> = BTreeMap::new();
    let mut wanted = Vec::new();
    let mut unresolved: Vec<(&ToolName, &Version)> = Vec::new();
    for (tool, version) in &pins {
        let tag = match catalog.tags(tool) {
            None => None,
            Some(repository) => match recorded_tag(&lock, tool, version) {
                Some(tag) => Some(tag),
                None => match vendor::tag(sys, catalog, repository, tool, version).await {
                    Ok(found) => {
                        texts.insert(found.checksums, Ok(found.text));
                        Some(found.tag)
                    }
                    Err(error) => {
                        failure.get_or_insert(error);
                        unresolved.push((tool, version));
                        continue;
                    }
                },
            },
        };
        for (platform, source) in catalog.sources(tool, version, tag.as_deref())? {
            wanted.push(Wanted {
                tool,
                version,
                platform,
                url: source.url,
                tag: tag.clone(),
                checksums: source.checksums,
            });
        }
    }
    let fresh = |wanted: &Wanted<'_>| {
        dry_run == DryRun::Off
            && lock
                .archive(wanted.tool, wanted.version, wanted.platform)
                .is_none_or(|locked| locked.url != wanted.url)
    };
    let mut files: BTreeMap<&str, (&ToolName, &Version)> = BTreeMap::new();
    for wanted in wanted.iter().filter(|wanted| fresh(wanted)) {
        if let Some(url) = &wanted.checksums
            && !texts.contains_key(url)
        {
            files.insert(url, (wanted.tool, wanted.version));
        }
    }
    let read: Vec<(String, Result<String, ToolError>)> = stream::iter(files)
        .map(|(url, (tool, version))| async move {
            (url.to_owned(), vendor::text(sys, tool, version, url).await)
        })
        .buffered(DOWNLOADS)
        .collect()
        .await;
    texts.extend(read);
    let results: Vec<Result<(LockOutcome, Option<Checksum>), ToolError>> = stream::iter(&wanted)
        .map(|wanted| lock_one(sys, &lock, &texts, wanted, fresh(wanted)))
        .buffered(DOWNLOADS)
        .collect()
        .await;

    let mut tools = Vec::new();
    let mut archives = Vec::new();
    for (wanted, result) in wanted.iter().zip(results) {
        match result {
            Ok((outcome, hash)) => {
                if let Some(hash) = &hash {
                    archives.push(LockedArchive {
                        tool: wanted.tool.clone(),
                        version: wanted.version.clone(),
                        platform: wanted.platform,
                        url: wanted.url.clone(),
                        tag: wanted.tag.clone(),
                        hash: hash.clone(),
                    });
                }
                tools.push(LockEntry {
                    tool: wanted.tool.clone(),
                    version: wanted.version.clone(),
                    platform: wanted.platform.to_string(),
                    outcome,
                    url: wanted.url.clone(),
                    hash,
                });
            }
            Err(error) => {
                archives.extend(lock.archives.iter().find(|old| wanted.holds(old)).cloned());
                failure.get_or_insert(error);
            }
        }
    }
    let kept = |old: &LockedArchive| {
        unresolved
            .iter()
            .any(|(tool, version)| old.tool == **tool && old.version == **version)
    };
    archives.extend(lock.archives.iter().filter(|old| kept(old)).cloned());
    let dropped = match dry_run {
        DryRun::Off => LockOutcome::Dropped,
        DryRun::On => LockOutcome::WouldDrop,
    };
    for old in &lock.archives {
        if !kept(old) && !wanted.iter().any(|wanted| wanted.holds(old)) {
            tools.push(LockEntry {
                tool: old.tool.clone(),
                version: old.version.clone(),
                platform: old.platform.to_string(),
                outcome: dropped,
                url: old.url.clone(),
                hash: Some(old.hash.clone()),
            });
        }
    }
    let changed = tools
        .iter()
        .any(|entry| matches!(entry.outcome, LockOutcome::Locked | LockOutcome::Dropped));
    if changed || (unreadable && dry_run == DryRun::Off) {
        lock_store::record_all(sys, &workspace.folder, archives)?;
    }
    if let Some(error) = failure {
        return Err(error.into());
    }
    tools.sort_by(|left, right| {
        (&left.tool, &left.version, &left.platform).cmp(&(
            &right.tool,
            &right.version,
            &right.platform,
        ))
    });
    Ok(ToolLockView {
        v: 1,
        dry_run,
        tools,
        empty: pins
            .is_empty()
            .then(|| "the workspace names no tools".to_owned()),
    })
}

/// The release tag the lock records for `version` of `tool`, on any platform.
fn recorded_tag(lock: &LockFile, tool: &ToolName, version: &Version) -> Option<String> {
    lock.archives
        .iter()
        .find(|archive| archive.tool == *tool && archive.version == *version)
        .and_then(|archive| archive.tag.clone())
}

/// The checksum of the archive `wanted` names: the one `lock` holds at the
/// same address unless it is `fresh`, the one its vendor's checksum file in
/// `texts` lists, or that of the downloaded archive for a tool without one.
async fn lock_one(
    sys: &dyn Sys,
    lock: &LockFile,
    texts: &BTreeMap<String, Result<String, ToolError>>,
    wanted: &Wanted<'_>,
    fresh: bool,
) -> Result<(LockOutcome, Option<Checksum>), ToolError> {
    if !fresh {
        return Ok(
            match lock.archive(wanted.tool, wanted.version, wanted.platform) {
                Some(locked) if locked.url == wanted.url => {
                    (LockOutcome::AlreadyLocked, Some(locked.hash.clone()))
                }
                _ => (LockOutcome::WouldLock, None),
            },
        );
    }
    let file = vendor::file_name(&wanted.url);
    let Some(url) = &wanted.checksums else {
        let bytes = archive::download(sys, wanted.tool, wanted.version, &wanted.url).await?;
        return Ok((LockOutcome::Locked, Some(Checksum::of(&bytes))));
    };
    let text = texts
        .get(url)
        .expect("every checksum file a fresh archive needs was read")
        .as_ref()
        .map_err(Clone::clone)?;
    let hash = vendor::listed(text, file).ok_or_else(|| ToolError::NotListed {
        tool: wanted.tool.clone(),
        version: wanted.version.clone(),
        file: file.to_owned(),
        url: url.clone(),
    })?;
    Ok((LockOutcome::Locked, Some(hash)))
}

impl Exits for ToolLockView {}
