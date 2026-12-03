//! The tools of a workspace on this machine: what the lock file pins and what
//! is unpacked.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use urepo_sys::{Platform, Sys};

use crate::config::{Checksum, LockFile};
use crate::error::Error;
use crate::key::ToolPin;
use crate::machine_state;
use crate::model::{Hash, PlatformScope, Project, ToolName, Version, Workspace};
use crate::tool::catalog::Catalog;
use crate::tool::tool_error::ToolError;

/// The lock file, the catalog and the folder of tools of this machine, read
/// once, so that each task asks its questions without reading anything.
///
/// Load it after [`install`](crate::tool::install), which
/// records the archives a first resolution finds.
#[derive(Clone, Debug)]
pub struct Toolbox {
    workspace: Workspace,
    platform: Platform,
    folder: PathBuf,
    lock: LockFile,
    catalog: Catalog,
}

impl Toolbox {
    /// The tools of `workspace` as `lock`, the lock file
    /// [`Configuration`](crate::config::Configuration) read, pins them for
    /// `platform`, found in `catalog`, and the folder of tools under the home
    /// folder.
    ///
    /// # Errors
    ///
    /// When the machine has no home folder.
    pub fn load(
        sys: &dyn Sys,
        workspace: &Workspace,
        lock: &LockFile,
        catalog: &Catalog,
        platform: Platform,
    ) -> Result<Self, Error> {
        Ok(Self {
            workspace: workspace.clone(),
            platform,
            folder: tools_folder(sys)?,
            lock: lock.clone(),
            catalog: catalog.clone(),
        })
    }

    /// The catalog the tools are found in.
    #[must_use]
    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }

    /// The same tools, as the lock pins them for `platform`.
    #[must_use]
    pub fn for_platform(&self, platform: Platform) -> Self {
        Self {
            platform,
            ..self.clone()
        }
    }

    /// The tools of `project` and their versions.
    #[must_use]
    pub fn resolve(&self, project: &Project) -> BTreeMap<ToolName, Version> {
        self.workspace.tools_of(project)
    }

    /// Each tool `project` resolves with its version and the hash of its
    /// archive, as the keys of its tasks of `scope` hold them: this
    /// platform's archive for a host task, and every archive the lock records
    /// for the version for a task with `platform = "any"`, so that its key is
    /// the same on every platform.
    ///
    /// # Errors
    ///
    /// [`ToolError::NotLocked`] for a tool the lock file has no archive of on
    /// this platform, and [`ToolError::UnsupportedHash`] for an archive whose
    /// hash is not BLAKE3.
    pub fn pins(
        &self,
        project: &Project,
        scope: PlatformScope,
    ) -> Result<BTreeMap<ToolName, ToolPin>, ToolError> {
        self.resolve(project)
            .into_iter()
            .map(|(tool, version)| {
                let hash = self.locked_hash(&tool, &version)?;
                let pin = match scope {
                    PlatformScope::Host | PlatformScope::Runner(_) => {
                        ToolPin::Host { version, hash }
                    }
                    PlatformScope::Any => ToolPin::Any {
                        hashes: self
                            .lock
                            .archives
                            .iter()
                            .filter(|archive| archive.tool == tool && archive.version == version)
                            .map(|archive| {
                                let hash = checked_hash(&tool, &version, &archive.hash)?;
                                Ok((archive.platform.to_string(), hash))
                            })
                            .collect::<Result<_, ToolError>>()?,
                        version,
                    },
                };
                Ok((tool, pin))
            })
            .collect()
    }

    /// The folders that go first on the `PATH` of `project`'s tasks: each
    /// tool in order of name, and each tool's folders in the catalog's order.
    ///
    /// # Errors
    ///
    /// [`ToolError::NotLocked`] or [`ToolError::NotInstalled`] for a tool that
    /// `urepo tool install` has not installed, and the catalog's errors for a
    /// tool it does not know.
    pub fn search_path(&self, sys: &dyn Sys, project: &Project) -> Result<Vec<PathBuf>, ToolError> {
        let mut folders = Vec::new();
        for (tool, version) in self.resolve(project) {
            let hash = self.locked_hash(&tool, &version)?;
            let folder = folder_of(&self.folder, &tool, &version, &hash);
            if sys.metadata(&folder)?.is_none() {
                return Err(ToolError::NotInstalled {
                    tool,
                    version,
                    folder,
                });
            }
            let source = self.catalog.source(&tool, &version, self.platform)?;
            folders.extend(source.bin.iter().map(|bin| folder.join(bin)));
        }
        Ok(folders)
    }

    /// The platform the lock file is read for.
    #[must_use]
    pub fn platform(&self) -> Platform {
        self.platform
    }

    fn locked_hash(&self, tool: &ToolName, version: &Version) -> Result<Hash, ToolError> {
        let archive = self
            .lock
            .archive(tool, version, self.platform)
            .ok_or_else(|| ToolError::NotLocked {
                tool: tool.clone(),
                version: version.clone(),
            })?;
        checked_hash(tool, version, &archive.hash)
    }
}

/// The hash the lock file records for an archive of `tool`, refused unless it
/// is BLAKE3, the hash urepo computes for archives.
pub(crate) fn checked_hash(
    tool: &ToolName,
    version: &Version,
    hash: &Checksum,
) -> Result<Hash, ToolError> {
    match hash {
        Checksum::Blake3(hash) => Ok(*hash),
        Checksum::Sha256 { .. } => Err(ToolError::UnsupportedHash {
            tool: tool.clone(),
            version: version.clone(),
            hash: hash.clone(),
        }),
    }
}

/// `~/.urepo/tools`, where every worktree's tools are unpacked once.
pub(crate) fn tools_folder(sys: &dyn Sys) -> Result<PathBuf, ToolError> {
    Ok(machine_state::tools(sys)?)
}

/// The folder of a tool under `tools`, named by tool, version and hash.
pub(crate) fn folder_of(tools: &Path, tool: &ToolName, version: &Version, hash: &Hash) -> PathBuf {
    tools.join(format!("{tool}-{version}-{}", hash.hex()))
}
