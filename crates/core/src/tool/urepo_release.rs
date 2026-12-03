//! The release of `urepo` a workspace pins, which the installed `urepo` runs
//! in its place when the versions differ.
//!
//! A release holds one archive per target, `urepo-v<version>-<target>.tar.gz`
//! or `.zip` on Windows, each with the command in a folder of the archive's
//! name, and `SHA256SUMS`, which `sha256sum` writes over the archives. Windows
//! on Arm runs the x64 build. The
//! archive is downloaded once per machine into `~/.urepo/versions/<version>`
//! and checked against `SHA256SUMS` before anything is written.

use std::path::{Path, PathBuf};

use urepo_sys::{Method, OperatingSystem, Platform, Request, Sys};

use crate::config::Configuration;
use crate::error::Error;
use crate::machine_state;
use crate::model::{ArchiveFormat, Version, sha256_hex};
use crate::tool::archive::{self, UnpackError};
use crate::tool::tool_error::ToolError;

/// Where the releases of `urepo` are.
const RELEASES: &str = "https://github.com/2xf-org/urepo/releases/download";

/// The program of the `urepo` that the workspace holding `folder` pins, when
/// it is not `running`, downloaded and checked first if this machine lacks
/// it. `None` when `folder` is in no workspace, its root file names no exact
/// `urepo` version, or names `running`.
///
/// # Errors
///
/// [`ToolError::NoUrepoRelease`] when the version has no release,
/// [`ToolError::NoUrepoArchive`] when the release has no archive for this
/// platform, and [`ToolError::UrepoDownload`] when a file of the release
/// cannot be downloaded, or the archive does not match `SHA256SUMS` or cannot
/// be unpacked.
pub async fn pinned_urepo(
    sys: &dyn Sys,
    folder: &Path,
    running: &Version,
) -> Result<Option<PathBuf>, Error> {
    let Some(version) = Configuration::pinned_urepo(sys, folder) else {
        return Ok(None);
    };
    if version == *running {
        return Ok(None);
    }
    let platform = sys.platform();
    let release = Release::of(&version, platform);
    let versions = machine_state::versions(sys)?;
    let installed = versions.join(version.as_str());
    let program = installed.join(release.program());
    if sys.metadata(&installed)?.is_some() {
        return Ok(Some(program));
    }
    let base = format!("{RELEASES}/v{version}");
    let sums = format!("{base}/SHA256SUMS");
    let text = match get(sys, &version, &sums).await? {
        Some(bytes) => String::from_utf8(bytes).map_err(|_| ToolError::UrepoDownload {
            version: version.clone(),
            url: sums.clone(),
            reason: "it is not UTF-8 text".to_owned(),
        })?,
        None => return Err(ToolError::NoUrepoRelease { version, url: sums }.into()),
    };
    let file = release.file();
    let expected = listed_digest(&text, &file).ok_or_else(|| ToolError::NoUrepoArchive {
        version: version.clone(),
        name: file.clone(),
        platform: platform.to_string(),
    })?;
    let url = format!("{base}/{file}");
    let bytes = get(sys, &version, &url)
        .await?
        .ok_or_else(|| ToolError::UrepoDownload {
            version: version.clone(),
            url: url.clone(),
            reason: "the server answered 404".to_owned(),
        })?;
    let actual = sha256_hex(&bytes);
    if actual != expected {
        return Err(ToolError::UrepoDownload {
            version,
            url,
            reason: format!(
                "it does not match SHA256SUMS: expected sha256:{expected}, got sha256:{actual}"
            ),
        }
        .into());
    }
    urepo_sys::remove_stale_partials(sys, &versions);
    urepo_sys::place_folder(sys, &installed, |staging| {
        archive::unpack(sys, &bytes, release.format, staging).map_err(|error| match error {
            UnpackError::Archive(reason) => ToolError::UrepoDownload {
                version: version.clone(),
                url: url.clone(),
                reason: format!("it cannot be unpacked: {reason}"),
            },
            UnpackError::Sys(error) => ToolError::Sys(error),
        })
    })?;
    Ok(Some(program))
}

/// The archive of one release of `urepo` for one platform.
struct Release {
    /// `urepo-v<version>-<target>`, the archive's name and its folder.
    name: String,
    format: ArchiveFormat,
    windows: bool,
}

impl Release {
    fn of(version: &Version, platform: Platform) -> Self {
        let windows = platform.operating_system == OperatingSystem::Windows;
        let target = if windows {
            "x86_64-pc-windows-msvc"
        } else {
            platform.rust_target()
        };
        Self {
            name: format!("urepo-v{version}-{target}"),
            format: if windows {
                ArchiveFormat::Zip
            } else {
                ArchiveFormat::TarGz
            },
            windows,
        }
    }

    /// The archive's file name.
    fn file(&self) -> String {
        format!("{}.{}", self.name, self.format.extension())
    }

    /// The command, relative to the folder the archive is unpacked into.
    fn program(&self) -> PathBuf {
        let command = if self.windows { "urepo.exe" } else { "urepo" };
        Path::new(&self.name).join(command)
    }
}

/// The body at `url`, or `None` when the server answers 404.
async fn get(sys: &dyn Sys, version: &Version, url: &str) -> Result<Option<Vec<u8>>, Error> {
    let failed = |reason: String| ToolError::UrepoDownload {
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
        Ok(response) if response.status == 200 => Ok(Some(response.body)),
        Ok(response) if response.status == 404 => Ok(None),
        Ok(response) => Err(failed(format!("the server answered {}", response.status)).into()),
        Err(urepo_sys::Error::Network { reason, .. }) => Err(failed(reason).into()),
        Err(error) => Err(error.into()),
    }
}

/// The digest `text`, in the form `sha256sum` writes, lists for `file`.
pub(crate) fn listed_digest(text: &str, file: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let (digest, name) = line.split_once(' ')?;
        let name = name.trim_start_matches([' ', '*']).trim_end();
        let digest = digest.to_ascii_lowercase();
        (name == file && digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .then_some(digest)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sha256sum_line_gives_the_digest_of_its_file_and_no_other() {
        let a = "a".repeat(64);
        let b = "B".repeat(64);
        let text = format!(
            "{a}  urepo-v0.1.0-x86_64-unknown-linux-gnu.tar.gz\n\
             {b} *urepo-v0.1.0-x86_64-pc-windows-msvc.zip\n"
        );
        assert_eq!(
            listed_digest(&text, "urepo-v0.1.0-x86_64-unknown-linux-gnu.tar.gz"),
            Some(a)
        );
        assert_eq!(
            listed_digest(&text, "urepo-v0.1.0-x86_64-pc-windows-msvc.zip"),
            Some("b".repeat(64))
        );
        assert_eq!(listed_digest(&text, "urepo-v0.1.0.tar.gz"), None);
    }

    #[test]
    fn windows_takes_the_zip_and_the_exe() {
        let version: Version = "0.1.0".parse().expect("a version");
        let windows = Release::of(&version, "windows-aarch64".parse().expect("a platform"));
        assert_eq!(windows.file(), "urepo-v0.1.0-x86_64-pc-windows-msvc.zip");
        assert_eq!(
            windows.program(),
            Path::new("urepo-v0.1.0-x86_64-pc-windows-msvc/urepo.exe")
        );
        let linux = Release::of(&version, "linux-aarch64".parse().expect("a platform"));
        assert_eq!(
            linux.file(),
            "urepo-v0.1.0-aarch64-unknown-linux-gnu.tar.gz"
        );
    }
}
