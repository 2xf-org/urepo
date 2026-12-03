//! Why a tool cannot be resolved, installed or used.

use std::path::PathBuf;

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::model::{Checksum, TaskAddress, ToolName, Version, words};

/// Why a tool cannot be resolved, installed or used.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ToolError {
    /// The catalog has no entry for the tool.
    #[error("the catalog has no tool `{tool}`; it has {}", words::names(known))]
    UnknownTool {
        /// The tool that was asked for.
        tool: ToolName,
        /// The tools the catalog has.
        known: Vec<String>,
    },
    /// No release tag of the tool's repository holds the version.
    #[error(
        "no release among the 100 newest tags of {repository} has {tool} {version}; set an \
         exact version it publishes"
    )]
    NoTag {
        /// The tool.
        tool: ToolName,
        /// The version that was asked for.
        version: Version,
        /// The GitHub repository whose tags were searched.
        repository: String,
    },
    /// The vendor's checksum file does not list the archive.
    #[error("{tool} {version}: {url} does not list {file}, so the archive does not exist")]
    NotListed {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
        /// The archive's file name.
        file: String,
        /// The address of the checksum file.
        url: String,
    },
    /// The catalog has the tool but no archive for this platform.
    #[error("the catalog has no {tool} {version} archive for {platform}")]
    UnsupportedPlatform {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
        /// The platform, such as `windows-aarch64`.
        platform: String,
    },
    /// The archive cannot be downloaded.
    #[error("cannot download {tool} {version} from {url}: {reason}")]
    Download {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
        /// The address.
        url: String,
        /// The status the server answered with, or what the network reported.
        reason: String,
    },
    /// The archive is not the one the lock file recorded.
    #[error("{tool} {version} does not match .urepo/urepo.lock: expected {expected}, got {actual}")]
    HashMismatch {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
        /// The checksum in the lock file.
        expected: Checksum,
        /// The checksum of what was downloaded.
        actual: Checksum,
    },
    /// The archive is damaged or unsafe to unpack.
    #[error("cannot unpack {tool} {version}: {reason}")]
    Unpack {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
        /// What is wrong with the archive.
        reason: String,
    },
    /// The tool is not locked, so there is no checksum to check it against.
    #[error(
        "{tool} {version} is not in .urepo/urepo.lock for this platform; run `urepo tool lock`"
    )]
    NotLocked {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
    },
    /// Tasks whose keys cannot be computed, because the lock file has no
    /// archive of a tool they need for the platform they run on.
    #[error(
        "the keys of {} cannot be computed: .urepo/urepo.lock has no archive of {} for their platform; \
         run `urepo tool lock` and commit .urepo/urepo.lock",
        words::names(tasks),
        words::names(tools)
    )]
    NotLockedForTasks {
        /// Each tool and version, such as `node 24.18.0`.
        tools: Vec<String>,
        /// The tasks.
        tasks: Vec<TaskAddress>,
    },
    /// The tool is locked but not unpacked on this machine.
    #[error("{tool} {version} is not installed ({}); run `urepo tool install`", folder.display())]
    NotInstalled {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
        /// The folder it would be in.
        folder: PathBuf,
    },
    /// The version of `urepo` the root file names has no release.
    #[error(
        "urepo {version} has no release: {url} is not there; set `urepo` in .urepo/urepo.toml to a \
         released version"
    )]
    NoUrepoRelease {
        /// The version `urepo` names.
        version: Version,
        /// The address of its `SHA256SUMS`.
        url: String,
    },
    /// The release of `urepo` the root file names has no archive for this
    /// platform.
    #[error("urepo {version} has no archive {name} for {platform}")]
    NoUrepoArchive {
        /// The version.
        version: Version,
        /// The archive's name.
        name: String,
        /// The platform, such as `windows-aarch64`.
        platform: String,
    },
    /// A file of the release of `urepo` the root file names cannot be
    /// downloaded or read.
    #[error("cannot download urepo {version} from {url}: {reason}")]
    UrepoDownload {
        /// The version.
        version: Version,
        /// The address.
        url: String,
        /// The status the server answered with, what the network reported,
        /// or what is wrong with the file.
        reason: String,
    },
    /// The world refused a call.
    #[error(transparent)]
    Sys(#[from] urepo_sys::Error),
}

impl Fault for ToolError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::UnknownTool { .. }
            | Self::NoTag { .. }
            | Self::NotListed { .. }
            | Self::UnsupportedPlatform { .. }
            | Self::NotLocked { .. }
            | Self::NotLockedForTasks { .. }
            | Self::NotInstalled { .. }
            | Self::NoUrepoRelease { .. }
            | Self::NoUrepoArchive { .. } => ExitStatus::Invalid,
            Self::Download { .. }
            | Self::UrepoDownload { .. }
            | Self::HashMismatch { .. }
            | Self::Unpack { .. }
            | Self::Sys(_) => ExitStatus::Failed,
        }
    }
}
