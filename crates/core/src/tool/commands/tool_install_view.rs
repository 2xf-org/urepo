//! Installing the tools of a workspace: `urepo tool install`.
//!
//! A tool is unpacked once per machine under `~/.urepo/tools`, in a folder
//! named by tool, version and checksum, from the archive `.urepo/urepo.lock`
//! records, which is checked before anything is written. Installing never
//! changes the lock; `urepo tool lock` writes it.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use futures::future;
use serde::Serialize;
use urepo_sys::{Created, Platform, Sys};

use crate::config::{Configuration, LockFile};
use crate::error::{Error, Exits};
use crate::model::{Checksum, DryRun, Project, ToolName, Version, Workspace};
use crate::tool::archive;
use crate::tool::tool_error::ToolError;
use crate::tool::toolbox;

/// What happened to one tool.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallOutcome {
    /// It was downloaded, checked and unpacked.
    Installed,
    /// It was unpacked already, here or by another installation.
    AlreadyInstalled,
    /// A dry run: it would be downloaded, checked and unpacked.
    WouldInstall,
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
    /// The checksum of its archive.
    pub hash: Checksum,
    /// Where it is, or would be.
    pub folder: PathBuf,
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
    /// Every tool the projects resolve, sorted by tool and version.
    pub tools: Vec<InstalledTool>,
    /// When there is no tool to install, the line text prints instead of
    /// the table, and `null` otherwise.
    pub empty: Option<String>,
}

/// Installs every tool that `projects` resolve on this platform, and with
/// no projects, the root's `[tools]` table, from the archives the lock file
/// records. The tools proceed together.
///
/// # Errors
///
/// [`ToolError::NotLocked`] for a tool the lock file lacks on this platform;
/// otherwise the first failure, in the order of the tools. The other tools
/// finish first, and a tool that failed leaves nothing installed.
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
    let tools = toolbox::tools_folder(sys)?;
    if dry_run == DryRun::Off {
        urepo_sys::remove_stale_partials(sys, &tools);
    }
    let platform = sys.platform();
    let outcomes =
        future::join_all(wanted.iter().map(|(tool, version)| {
            install_one(sys, &lock, platform, &tools, tool, version, dry_run)
        }))
        .await;
    Ok(ToolInstallView {
        v: 1,
        platform: platform.to_string(),
        dry_run,
        tools: outcomes.into_iter().collect::<Result<_, _>>()?,
        empty: wanted
            .is_empty()
            .then(|| "no project resolves a tool".to_owned()),
    })
}

async fn install_one(
    sys: &dyn Sys,
    lock: &LockFile,
    platform: Platform,
    tools: &Path,
    tool: &ToolName,
    version: &Version,
    dry_run: DryRun,
) -> Result<InstalledTool, Error> {
    let locked = lock
        .archive(tool, version, platform)
        .ok_or_else(|| ToolError::NotLocked {
            tool: tool.clone(),
            version: version.clone(),
        })?;
    let folder = toolbox::folder_of(tools, tool, version, &locked.hash);
    let outcome = if sys.metadata(&folder)?.is_some() {
        InstallOutcome::AlreadyInstalled
    } else if dry_run == DryRun::On {
        InstallOutcome::WouldInstall
    } else {
        match archive::install(sys, locked, &folder).await? {
            Created::New => InstallOutcome::Installed,
            Created::Existed => InstallOutcome::AlreadyInstalled,
        }
    };
    Ok(InstalledTool {
        tool: tool.clone(),
        version: version.clone(),
        outcome,
        url: locked.url.clone(),
        hash: locked.hash.clone(),
        folder,
    })
}

impl Exits for ToolInstallView {}
