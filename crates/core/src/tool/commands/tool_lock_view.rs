//! Locking the tools of a workspace for every platform: `urepo tool lock`.
//!
//! For each tool the workspace pins, the archive of every platform its catalog
//! entry or tool file defines is downloaded and hashed, and its address and
//! hash are recorded in `.urepo/urepo.lock`. Nothing is unpacked. An entry
//! that already holds the catalog's address and a BLAKE3 hash is kept without
//! a download, and an entry no pin resolves is dropped, so the lock holds
//! exactly the workspace's pins.

use std::collections::BTreeSet;

use futures::StreamExt as _;
use futures::stream;
use serde::Serialize;
use urepo_sys::{Platform, Sys};

use crate::config::{Checksum, Configuration, LockFile, LockedArchive};
use crate::error::{Error, Exits};
use crate::model::{DryRun, Hash, Project, ToolName, Version, Workspace};
use crate::tool::archive;
use crate::tool::catalog::Catalog;
use crate::tool::lock_store;
use crate::tool::tool_error::ToolError;
use crate::tool::toolbox;
use crate::tool::urepo_pin::{self, UrepoPin};

/// How many archives download at once; each stays in memory until it is hashed.
const DOWNLOADS: usize = 4;

/// What happened to one archive of the lock.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum LockOutcome {
    /// It was downloaded and hashed, and its address and hash recorded.
    Locked,
    /// The lock held it at the catalog's address already.
    AlreadyLocked,
    /// A dry run: it would be downloaded, hashed and recorded.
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
    /// The BLAKE3 hash of the archive; `None` when a dry run has not
    /// downloaded it, or a dropped entry recorded another hash.
    pub hash: Option<Hash>,
}

/// The view of `urepo tool lock`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolLockView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether anything was changed.
    pub dry_run: DryRun,
    /// The pin of `urepo` itself, `None` when the workspace root has no `urepo`
    /// script to read it.
    pub urepo: Option<UrepoPin>,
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
/// archive. Up to four archives download together. When the `urepo`
/// script is at the root, `urepo` itself is pinned first, from its release's
/// `SHA256SUMS`.
///
/// # Errors
///
/// When the catalog cannot address a tool, before any download; when `urepo`
/// cannot be pinned, before any tool; otherwise the first failure, in the
/// order of the archives. The other archives finish first, and those that
/// were hashed are recorded.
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
    let mut wanted = Vec::new();
    for (tool, version) in &pins {
        for (platform, source) in catalog.sources(tool, version)? {
            wanted.push(Wanted {
                tool,
                version,
                platform,
                url: source.url,
            });
        }
    }
    let lock = Configuration::read_lock(sys, &workspace.folder)?;
    let urepo = urepo_pin::pin(sys, workspace, &lock, dry_run).await?;
    let results: Vec<Result<(LockOutcome, Option<Hash>), ToolError>> = stream::iter(&wanted)
        .map(|wanted| lock_one(sys, &lock, wanted, dry_run))
        .buffered(DOWNLOADS)
        .collect()
        .await;

    let mut tools = Vec::new();
    let mut archives = Vec::new();
    let mut failure = None;
    for (wanted, result) in wanted.iter().zip(results) {
        match result {
            Ok((outcome, hash)) => {
                if let Some(hash) = hash {
                    archives.push(LockedArchive {
                        tool: wanted.tool.clone(),
                        version: wanted.version.clone(),
                        platform: wanted.platform,
                        url: wanted.url.clone(),
                        hash: Checksum::Blake3(hash),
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
    let dropped = match dry_run {
        DryRun::Off => LockOutcome::Dropped,
        DryRun::On => LockOutcome::WouldDrop,
    };
    for old in &lock.archives {
        if !wanted.iter().any(|wanted| wanted.holds(old)) {
            tools.push(LockEntry {
                tool: old.tool.clone(),
                version: old.version.clone(),
                platform: old.platform.to_string(),
                outcome: dropped,
                url: old.url.clone(),
                hash: toolbox::checked_hash(&old.tool, &old.version, &old.hash).ok(),
            });
        }
    }
    let changed = tools
        .iter()
        .any(|entry| matches!(entry.outcome, LockOutcome::Locked | LockOutcome::Dropped));
    if changed {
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
        urepo,
        tools,
        empty: pins
            .is_empty()
            .then(|| "the workspace names no tools".to_owned()),
    })
}

/// Hashes the archive `wanted` names, unless `lock` holds it at the same
/// address with a BLAKE3 hash.
async fn lock_one(
    sys: &dyn Sys,
    lock: &LockFile,
    wanted: &Wanted<'_>,
    dry_run: DryRun,
) -> Result<(LockOutcome, Option<Hash>), ToolError> {
    if let Some(locked) = lock.archive(wanted.tool, wanted.version, wanted.platform)
        && locked.url == wanted.url
        && let Checksum::Blake3(hash) = locked.hash
    {
        return Ok((LockOutcome::AlreadyLocked, Some(hash)));
    }
    if dry_run == DryRun::On {
        return Ok((LockOutcome::WouldLock, None));
    }
    let bytes = archive::download(sys, wanted.tool, wanted.version, &wanted.url).await?;
    Ok((LockOutcome::Locked, Some(Hash::of(&bytes))))
}

impl Exits for ToolLockView {}
