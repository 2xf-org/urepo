//! The pin of `urepo` itself in `urepo.lock`: the SHA-256 checksum of
//! the release archive of each platform, which the `urepo` script checks its
//! download against.
//!
//! The checksums come from the release's `SHA256SUMS`, which the release
//! workflow writes with `sha256sum` over the archives
//! `urepo-v<version>-<target>.tar.gz` and `.zip`. urepo pins only when
//! the `urepo` script is at the workspace root, because nothing else reads the
//! pin.

use serde::Serialize;
use urepo_sys::{Method, Platform, Request, Sys};

use crate::config::{Checksum, LockFile, LockedUrepo, PlatformChecksum};
use crate::error::Error;
use crate::model::{DryRun, Version, Workspace};
use crate::tool::lock_store;
use crate::tool::tool_error::ToolError;

/// Where the releases of `urepo` are, unless `UREPO_RELEASES` names a mirror,
/// as the `urepo` script reads it.
const RELEASES: &str = "https://github.com/2xf-org/urepo/releases/download";

/// What `urepo tool install` or `urepo tool lock` did with the pin of `urepo`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UrepoPin {
    /// The version `urepo` of the root file names.
    pub version: Version,
    /// What happened.
    pub outcome: UrepoPinOutcome,
    /// The platforms the lock holds a checksum for, sorted; empty in a dry
    /// run that would record them.
    pub platforms: Vec<String>,
}

/// What happened to the pin of `urepo`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UrepoPinOutcome {
    /// The checksums were read from the release and recorded.
    Recorded,
    /// The lock pinned the version, with a checksum for this platform.
    AlreadyRecorded,
    /// A dry run: the checksums would be read and recorded.
    WouldRecord,
}

/// Pins the `urepo` that `workspace` names in `lock`, unless it is pinned with
/// a checksum for this platform already, or the workspace root has no `urepo`
/// script. `None` when there is no script.
///
/// # Errors
///
/// [`ToolError::NoUrepoRelease`] when the version has no release, and
/// [`ToolError::UrepoChecksums`] when its `SHA256SUMS` cannot be read; the lock
/// is left as it was.
pub(crate) async fn pin(
    sys: &dyn Sys,
    workspace: &Workspace,
    lock: &LockFile,
    dry_run: DryRun,
) -> Result<Option<UrepoPin>, Error> {
    if sys.metadata(&workspace.folder.join("urepo"))?.is_none() {
        return Ok(None);
    }
    let version = &workspace.urepo;
    let pinned = lock
        .urepo
        .as_ref()
        .filter(|locked| locked.version == *version);
    let done = |outcome, checksums: &[PlatformChecksum]| {
        let mut platforms: Vec<String> = checksums
            .iter()
            .map(|entry| entry.platform.to_string())
            .collect();
        platforms.sort();
        Ok(Some(UrepoPin {
            version: version.clone(),
            outcome,
            platforms,
        }))
    };
    if let Some(locked) = pinned
        && locked
            .checksums
            .iter()
            .any(|entry| entry.platform == sys.platform())
    {
        return done(UrepoPinOutcome::AlreadyRecorded, &locked.checksums);
    }
    if dry_run == DryRun::On {
        return done(UrepoPinOutcome::WouldRecord, &[]);
    }
    let base = sys
        .variable("UREPO_RELEASES")
        .filter(|base| !base.is_empty())
        .unwrap_or_else(|| RELEASES.to_owned());
    let url = format!("{base}/v{version}/SHA256SUMS");
    let failed = |reason: String| ToolError::UrepoChecksums {
        version: version.clone(),
        url: url.clone(),
        reason,
    };
    let request = Request {
        method: Method::Get,
        url: url.clone(),
        headers: Vec::new(),
        body: Vec::new(),
    };
    let text = match sys.http(request).await {
        Ok(response) if response.status == 200 => String::from_utf8(response.body)
            .map_err(|_| failed("it is not UTF-8 text".to_owned()))?,
        Ok(response) if response.status == 404 => {
            return Err(ToolError::NoUrepoRelease {
                version: version.clone(),
                url,
            }
            .into());
        }
        Ok(response) => {
            return Err(failed(format!("the server answered {}", response.status)).into());
        }
        Err(urepo_sys::Error::Network { reason, .. }) => return Err(failed(reason).into()),
        Err(error) => return Err(error.into()),
    };
    let checksums = checksums(&text, version).map_err(failed)?;
    lock_store::record_urepo(
        sys,
        &workspace.folder,
        LockedUrepo {
            version: version.clone(),
            checksums: checksums.clone(),
        },
    )?;
    done(UrepoPinOutcome::Recorded, &checksums)
}

/// The checksum of each platform's archive of `version` in the text of
/// `SHA256SUMS`, or why the text cannot be read. A line for a file that is
/// no archive of `urepo` for a known platform is passed over.
fn checksums(text: &str, version: &Version) -> Result<Vec<PlatformChecksum>, String> {
    let prefix = format!("urepo-v{version}-");
    let mut checksums = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let Some((hex, name)) = line.split_once(' ') else {
            return Err(format!(
                "line {} is not a checksum and a file name",
                index + 1
            ));
        };
        let name = name.trim_start_matches([' ', '*']);
        let target = name.strip_prefix(&prefix).and_then(|rest| {
            rest.strip_suffix(".tar.gz")
                .or_else(|| rest.strip_suffix(".zip"))
        });
        let Some(platform) = target.and_then(|target| {
            Platform::ALL
                .into_iter()
                .find(|platform| platform.rust_target() == target)
        }) else {
            continue;
        };
        let checksum: Checksum = format!("sha256:{hex}")
            .parse()
            .map_err(|_| format!("line {} has no SHA-256 checksum", index + 1))?;
        checksums.push(PlatformChecksum { platform, checksum });
    }
    if checksums.is_empty() {
        return Err(format!("it lists no archive named {prefix}<target>"));
    }
    Ok(checksums)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tool::urepo_script::UREPO_SCRIPT;

    /// The script stands alone, so it spells the address too.
    #[test]
    fn the_script_downloads_from_the_same_address() {
        assert!(UREPO_SCRIPT.starts_with("#!/bin/sh\n"));
        assert!(UREPO_SCRIPT.contains(&format!("${{UREPO_RELEASES:-{RELEASES}}}/v$version/")));
    }

    #[test]
    fn sha256sum_lines_give_a_checksum_per_platform_and_skip_other_files() {
        let a = "a".repeat(64);
        let b = "b".repeat(64);
        let text = format!(
            "{a}  urepo-v0.1.0-x86_64-unknown-linux-gnu.tar.gz\n\
             {b} *urepo-v0.1.0-x86_64-pc-windows-msvc.zip\n\
             {a}  notes.txt\n"
        );
        let found = checksums(&text, &"0.1.0".parse().unwrap()).unwrap();
        let shown: Vec<String> = found
            .iter()
            .map(|entry| format!("{} {}", entry.platform, entry.checksum))
            .collect();
        assert_eq!(
            shown,
            [
                format!("linux-x86_64 sha256:{a}"),
                format!("windows-x86_64 sha256:{b}")
            ]
        );
    }

    #[test]
    fn a_list_without_an_archive_of_the_version_cannot_be_read() {
        let text = format!(
            "{}  urepo-v0.0.9-x86_64-apple-darwin.tar.gz\n",
            "c".repeat(64)
        );
        let error = checksums(&text, &"0.1.0".parse().unwrap()).unwrap_err();
        assert_eq!(error, "it lists no archive named urepo-v0.1.0-<target>");
    }
}
