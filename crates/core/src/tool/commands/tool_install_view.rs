//! Installing the tools of a workspace: `urepo tool install`.
//!
//! A tool is unpacked once per machine under `~/.urepo/tools`, in a folder
//! named by tool, version and hash. The archive is downloaded and checked
//! before anything is written; it is unpacked into a staging folder beside the
//! tools, and the staging folder is renamed into place. A killed installation
//! therefore leaves no tool or a whole one, and of two installations that
//! race, one renames first and the other finds the folder there.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use futures::future;
use serde::Serialize;
use urepo_sys::{Created, Method, Platform, Request, Sys};

use crate::config::{Checksum, Configuration, LockFile, LockedArchive};
use crate::error::{Error, Exits};
use crate::model::{DryRun, Hash, Project, ToolName, Version, Workspace};
use crate::tool::archive::{self, ArchiveFormat, UnpackError};
use crate::tool::catalog::Catalog;
use crate::tool::lock_store;
use crate::tool::tool_error::ToolError;
use crate::tool::toolbox;
use crate::tool::urepo_pin::{self, UrepoPin};

/// What happened to one tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallOutcome {
    /// It was downloaded, checked and unpacked.
    Installed,
    /// It was unpacked already, here or by another installation.
    AlreadyInstalled,
    /// A dry run: it is locked and would be downloaded, checked and unpacked.
    WouldInstall,
    /// A dry run: it is not locked, so its first resolution would download it
    /// and record its address and hash.
    WouldResolve,
}

/// One tool of an installation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstalledTool {
    /// The tool.
    pub tool: ToolName,
    /// Its version.
    pub version: Version,
    /// What happened.
    pub outcome: InstallOutcome,
    /// The address of its archive.
    pub url: String,
    /// The hash of its archive, unless a dry run has not resolved it yet.
    pub hash: Option<Hash>,
    /// Where it is, or would be; `None` when the hash is not known yet.
    pub folder: Option<PathBuf>,
}

/// The view of `urepo tool install`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolInstallView {
    /// The version of this view, 1.
    pub v: u32,
    /// The platform, such as `linux-x86_64`.
    pub platform: String,
    /// Whether anything was changed.
    pub dry_run: DryRun,
    /// The pin of `urepo` itself, `None` when the workspace root has no `urepo`
    /// script to read it.
    pub urepo: Option<UrepoPin>,
    /// Every tool the projects resolve, sorted by tool and version.
    pub tools: Vec<InstalledTool>,
    /// When there is no tool to install, the line text prints instead of
    /// the table, and `null` otherwise.
    pub empty: Option<String>,
}

/// What every tool of one installation shares.
struct Installation<'call> {
    workspace: &'call Path,
    platform: Platform,
    tools: &'call Path,
    catalog: &'call Catalog,
    lock: &'call LockFile,
    dry_run: DryRun,
}

/// Installs every tool that `projects` resolve on this platform, and with
/// no projects, the root's `[tools]` table. The tools proceed together.
///
/// A tool the lock file has no archive of is resolved through the catalog,
/// and its address and hash are recorded in `.urepo/urepo.lock`. A tool the
/// lock file has is checked against its hash. When the `urepo` script is at
/// the root, `urepo` itself is pinned first, from its release's
/// `SHA256SUMS`.
///
/// # Errors
///
/// When `urepo` cannot be pinned, before any tool; otherwise the first
/// failure, in the order of the tools. The other tools finish first, and
/// a tool that failed leaves nothing installed.
pub async fn install(
    sys: &dyn Sys,
    workspace: &Workspace,
    projects: &[&Project],
    dry_run: DryRun,
) -> Result<ToolInstallView, Error> {
    let mut wanted: BTreeSet<(ToolName, Version)> = BTreeSet::new();
    if projects.is_empty() {
        wanted.extend(workspace.tools.clone());
    }
    for project in projects {
        wanted.extend(workspace.tools_of(project));
    }
    let lock = Configuration::read_lock(sys, &workspace.folder)?;
    let urepo = urepo_pin::pin(sys, workspace, &lock, dry_run).await?;
    let lock = if matches!(
        urepo,
        Some(UrepoPin {
            outcome: urepo_pin::UrepoPinOutcome::Recorded,
            ..
        })
    ) {
        Configuration::read_lock(sys, &workspace.folder)?
    } else {
        lock
    };
    let tools = toolbox::tools_folder(sys)?;
    let catalog = Catalog::bundled();
    if dry_run == DryRun::Off {
        urepo_sys::remove_stale_partials(sys, &tools);
    }
    let installation = Installation {
        workspace: &workspace.folder,
        platform: sys.platform(),
        tools: &tools,
        catalog,
        lock: &lock,
        dry_run,
    };
    let outcomes = future::join_all(
        wanted
            .iter()
            .map(|(tool, version)| install_one(sys, &installation, tool, version)),
    )
    .await;
    Ok(ToolInstallView {
        v: 1,
        platform: installation.platform.to_string(),
        dry_run,
        urepo,
        tools: outcomes.into_iter().collect::<Result<_, _>>()?,
        empty: wanted
            .is_empty()
            .then(|| "no project resolves a tool".to_owned()),
    })
}

async fn install_one(
    sys: &dyn Sys,
    installation: &Installation<'_>,
    tool: &ToolName,
    version: &Version,
) -> Result<InstalledTool, Error> {
    let done = |outcome, url: &str, hash: Option<Hash>, folder: Option<PathBuf>| {
        Ok(InstalledTool {
            tool: tool.clone(),
            version: version.clone(),
            outcome,
            url: url.to_owned(),
            hash,
            folder,
        })
    };
    if let Some(locked) = installation
        .lock
        .archive(tool, version, installation.platform)
    {
        let expected = toolbox::checked_hash(tool, version, &locked.hash)?;
        let folder = toolbox::folder_of(installation.tools, tool, version, &expected);
        let present = |folder| {
            done(
                InstallOutcome::AlreadyInstalled,
                &locked.url,
                Some(expected),
                Some(folder),
            )
        };
        if sys.metadata(&folder)?.is_some() {
            return present(folder);
        }
        if installation.dry_run == DryRun::On {
            return done(
                InstallOutcome::WouldInstall,
                &locked.url,
                Some(expected),
                Some(folder),
            );
        }
        let bytes = download(sys, tool, version, &locked.url).await?;
        let actual = Hash::of(&bytes);
        if actual != expected {
            return Err(ToolError::HashMismatch {
                tool: tool.clone(),
                version: version.clone(),
                expected,
                actual,
            }
            .into());
        }
        let format = format_of(tool, version, &locked.url)?;
        let outcome = place(sys, tool, version, &bytes, format, &folder)?;
        return done(outcome, &locked.url, Some(expected), Some(folder));
    }
    let source = installation
        .catalog
        .source(tool, version, installation.platform)?;
    if installation.dry_run == DryRun::On {
        return done(InstallOutcome::WouldResolve, &source.url, None, None);
    }
    let bytes = download(sys, tool, version, &source.url).await?;
    let hash = Hash::of(&bytes);
    lock_store::record(
        sys,
        installation.workspace,
        LockedArchive {
            tool: tool.clone(),
            version: version.clone(),
            platform: installation.platform,
            url: source.url.clone(),
            hash: Checksum::Blake3(hash),
        },
    )?;
    let folder = toolbox::folder_of(installation.tools, tool, version, &hash);
    let outcome = if sys.metadata(&folder)?.is_some() {
        InstallOutcome::AlreadyInstalled
    } else {
        place(sys, tool, version, &bytes, source.format, &folder)?
    };
    done(outcome, &source.url, Some(hash), Some(folder))
}

/// Unpacks `bytes` into a temporary folder beside `folder` and renames it into place.
fn place(
    sys: &dyn Sys,
    tool: &ToolName,
    version: &Version,
    bytes: &[u8],
    format: ArchiveFormat,
    folder: &Path,
) -> Result<InstallOutcome, ToolError> {
    let created = urepo_sys::place_folder(sys, folder, |staging| {
        archive::unpack(sys, bytes, format, staging).map_err(|error| match error {
            UnpackError::Archive(reason) => ToolError::Unpack {
                tool: tool.clone(),
                version: version.clone(),
                reason,
            },
            UnpackError::Sys(error) => ToolError::Sys(error),
        })
    })?;
    Ok(match created {
        Created::New => InstallOutcome::Installed,
        Created::Existed => InstallOutcome::AlreadyInstalled,
    })
}

/// Reads the whole archive at `url`.
async fn download(
    sys: &dyn Sys,
    tool: &ToolName,
    version: &Version,
    url: &str,
) -> Result<Vec<u8>, ToolError> {
    let failed = |reason: String| ToolError::Download {
        tool: tool.clone(),
        version: version.clone(),
        url: url.to_owned(),
        reason,
    };
    let request = Request {
        method: Method::Get,
        url: url.to_owned(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    match sys.http(request).await {
        Ok(response) if response.status == 200 => Ok(response.body),
        Ok(response) => Err(failed(format!("the server answered {}", response.status))),
        Err(urepo_sys::Error::Network { reason, .. }) => Err(failed(reason)),
        Err(error) => Err(error.into()),
    }
}

/// The format of an archive a lock file records, which names only its address.
fn format_of(tool: &ToolName, version: &Version, url: &str) -> Result<ArchiveFormat, ToolError> {
    [ArchiveFormat::TarGz, ArchiveFormat::Zip]
        .into_iter()
        .find(|format| url.ends_with(&format!(".{}", format.extension())))
        .ok_or_else(|| ToolError::Unpack {
            tool: tool.clone(),
            version: version.clone(),
            reason: format!("{url} is neither a .tar.gz nor a .zip"),
        })
}

impl Exits for ToolInstallView {}
