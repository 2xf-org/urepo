//! Why a tool cannot be resolved, installed or used.

use std::path::PathBuf;

use thiserror::Error;

use crate::config::Checksum;
use crate::error::{ExitStatus, Fault};
use crate::model::{Hash, TaskAddress, ToolName, Version, words};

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
    /// The catalog does not know the version, so it has no release tag for it.
    #[error("the catalog has no {tool} {version}; it has {}", words::names(known))]
    UnknownVersion {
        /// The tool.
        tool: ToolName,
        /// The version that was asked for.
        version: Version,
        /// The versions the catalog has.
        known: Vec<String>,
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
    /// The lock file records a hash of a tool's archive that is not BLAKE3,
    /// the only hash urepo computes for archives.
    #[error(
        ".urepo/urepo.lock records {hash} for {tool} {version}, and archives are hashed with b3; \
         remove that entry from .urepo/urepo.lock so that `urepo tool install` resolves it again"
    )]
    UnsupportedHash {
        /// The tool.
        tool: ToolName,
        /// Its version.
        version: Version,
        /// The recorded hash.
        hash: Checksum,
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
        /// The hash in the lock file.
        expected: Hash,
        /// The hash of what was downloaded.
        actual: Hash,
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
    /// The tool is not locked, so there is no hash to name its folder by.
    #[error("{tool} {version} is not in .urepo/urepo.lock; run `urepo tool install`")]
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
         run `urepo tool install` and commit .urepo/urepo.lock",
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
            | Self::UnknownVersion { .. }
            | Self::UnsupportedPlatform { .. }
            | Self::UnsupportedHash { .. }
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
