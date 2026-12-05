//! Why a tool cannot be locked, installed, or run.

use thiserror::Error;

/// Why a tool cannot be locked, installed, or run. Each message names its fix.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ToolError {
    /// `urepo.lock` has no entry for a pin.
    #[error(
        "urepo.lock is behind urepo.toml: {} not in it\n  fix: {fix}",
        missing(pins)
    )]
    Behind {
        /// Each pin that the lock does not hold, such as `node 24.19.0`.
        pins: Vec<String>,
        /// What corrects it: `urepo install` on a laptop, and a commit of
        /// the lock in CI.
        fix: String,
    },
    /// `urepo.lock` is not a lock that urepo can read.
    #[error("urepo.lock cannot be read: {reason}\n  fix: remove urepo.lock, and run urepo install")]
    Unreadable {
        /// What is wrong.
        reason: String,
    },
    /// No known tool and no `[tool.<name>]` has the name.
    #[error(
        "{tool} is not a tool that urepo knows\n  fix: add a [tool.{tool}] table with url and programs"
    )]
    Unknown {
        /// The name.
        tool: String,
    },
    /// The tool has no build for this platform.
    #[error(
        "{tool} {version} has no build for {platform}\n  fix: pin a version of {tool} that has one"
    )]
    NoBuild {
        /// The tool.
        tool: String,
        /// Its version.
        version: String,
        /// The platform, such as `linux-riscv64`.
        platform: String,
    },
    /// `targets` of a `[tool.<name>]` names no platform of urepo.
    #[error(
        "{platform} in targets of [tool.{tool}] is not a platform\n  fix: name each platform as urepo does: linux-x86_64, linux-aarch64, macos-x86_64, macos-aarch64, windows-x86_64, or windows-aarch64"
    )]
    UnknownPlatform {
        /// The tool.
        tool: String,
        /// The name in `targets`.
        platform: String,
    },
    /// The archive of a pin has no program of the name of the pin.
    #[error(
        "the archive of {tool} {version} has no program {tool}\n  fix: correct url or programs in [tool.{tool}] of urepo.toml"
    )]
    NoProgram {
        /// The tool.
        tool: String,
        /// Its version.
        version: String,
    },
    /// A file of a tool cannot be downloaded.
    #[error(
        "cannot download {tool} {version} from {url}: {reason}\n  fix: check the version and the network, then run urepo install"
    )]
    Download {
        /// The tool.
        tool: String,
        /// Its version.
        version: String,
        /// The address.
        url: String,
        /// What the server or the network said.
        reason: String,
    },
    /// The publisher of a tool does not list the archive of a version.
    #[error(
        "{tool} {version} is not published: {url} does not list {file}\n  fix: pin a version of {tool} that is published"
    )]
    NotPublished {
        /// The tool.
        tool: String,
        /// Its version.
        version: String,
        /// The name of the archive.
        file: String,
        /// The address of the list of checksums.
        url: String,
    },
    /// The key `urepo` pins a version of urepo that is not published for
    /// this platform.
    #[error(
        "urepo {version} is not published for this machine: {url} does not list it\n  fix: pin a published version in the key urepo of urepo.toml, such as urepo = \"{running}\", the version that runs now"
    )]
    UrepoNotPublished {
        /// The pinned version.
        version: String,
        /// The address of its list of checksums.
        url: String,
        /// The version of the urepo that runs now.
        running: String,
    },
    /// The archive is not the one that `urepo.lock` holds.
    #[error(
        "{tool} {version} from {url} does not match the checksum in urepo.lock\n  fix: check the address, then remove its entries from urepo.lock and run urepo install"
    )]
    Mismatch {
        /// The tool.
        tool: String,
        /// Its version.
        version: String,
        /// The address.
        url: String,
    },
    /// The archive is damaged, or holds a path that it must not.
    #[error("cannot unpack {tool} {version}: {reason}\n  fix: check the archive at its address")]
    Unpack {
        /// The tool.
        tool: String,
        /// Its version.
        version: String,
        /// What is wrong.
        reason: String,
    },
    /// The machine refused a call.
    #[error("{0}\n  fix: check the files and the network of this machine")]
    Sys(#[from] urepo_sys::Error),
}

/// `node 24.19.0 is`, or `node 24.19.0 and node 24.20.0 are`.
fn missing(pins: &[String]) -> String {
    match pins {
        [one] => format!("{one} is"),
        _ => format!("{} are", pins.join(" and ")),
    }
}

impl From<ToolError> for urepo_api::ExtensionError {
    fn from(error: ToolError) -> Self {
        Self::new(error.to_string())
    }
}
