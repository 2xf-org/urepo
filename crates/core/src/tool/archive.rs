//! Downloading and unpacking the archives of tools.
//!
//! The catalog's archives are `.tar.gz`, and `.zip` where a vendor ships one
//! for Windows. Both are read from memory and written through [`Sys`], so an
//! unpacked tool is files, executable bits and symbolic links, and a
//! simulated world can kill the unpacking at any step. An archive that
//! climbs out of its folder, or links outside it, is refused.

use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::EntryType;
use thiserror::Error;
use urepo_sys::{Created, Method, Request, Sys};
use zip::ZipArchive;

use crate::config::LockedArchive;
use crate::model::{ArchiveFormat, Checksum, ToolName, Version};
use crate::tool::tool_error::ToolError;

/// What went wrong while unpacking.
#[derive(Debug, Error)]
pub(crate) enum UnpackError {
    /// The archive is damaged, or holds a path it must not.
    #[error("{0}")]
    Archive(String),
    /// The world refused a file call.
    #[error(transparent)]
    Sys(#[from] urepo_sys::Error),
}

impl From<std::io::Error> for UnpackError {
    fn from(error: std::io::Error) -> Self {
        Self::Archive(error.to_string())
    }
}

impl From<zip::result::ZipError> for UnpackError {
    fn from(error: zip::result::ZipError) -> Self {
        Self::Archive(error.to_string())
    }
}

/// Reads the whole archive at `url`.
///
/// # Errors
///
/// [`ToolError::Download`] when the server answers anything but 200 or the
/// network fails.
pub(crate) async fn download(
    sys: &dyn Sys,
    tool: &ToolName,
    version: &Version,
    url: &str,
) -> Result<Vec<u8>, ToolError> {
    download_if_published(sys, tool, version, url)
        .await?
        .ok_or_else(|| ToolError::Download {
            tool: tool.clone(),
            version: version.clone(),
            url: url.to_owned(),
            reason: "the server answered 404".to_owned(),
        })
}

/// Reads the whole file at `url`, or `None` when the server answers 404.
///
/// # Errors
///
/// [`ToolError::Download`] when the server answers anything but 200 or 404,
/// or the network fails.
pub(crate) async fn download_if_published(
    sys: &dyn Sys,
    tool: &ToolName,
    version: &Version,
    url: &str,
) -> Result<Option<Vec<u8>>, ToolError> {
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
        Ok(response) if response.status == 200 => Ok(Some(response.body)),
        Ok(response) if response.status == 404 => Ok(None),
        Ok(response) => Err(failed(format!("the server answered {}", response.status))),
        Err(urepo_sys::Error::Network { reason, .. }) => Err(failed(reason)),
        Err(error) => Err(error.into()),
    }
}

/// Downloads the archive `locked` records, checks it against its checksum,
/// and unpacks it into `folder`, through a staging folder beside it that is
/// renamed into place. A killed installation therefore leaves no tool or a
/// whole one, and of two installations that race, one renames first and
/// the other finds the folder there.
///
/// # Errors
///
/// When the archive cannot be downloaded, does not match, or cannot be
/// unpacked; nothing is written then.
pub(crate) async fn install(
    sys: &dyn Sys,
    locked: &LockedArchive,
    folder: &Path,
) -> Result<Created, ToolError> {
    let (tool, version) = (&locked.tool, &locked.version);
    let bytes = download(sys, tool, version, &locked.url).await?;
    let actual = Checksum::of(&bytes);
    if actual != locked.hash {
        return Err(ToolError::HashMismatch {
            tool: tool.clone(),
            version: version.clone(),
            expected: locked.hash.clone(),
            actual,
        });
    }
    let format = [ArchiveFormat::TarGz, ArchiveFormat::Zip]
        .into_iter()
        .find(|format| locked.url.ends_with(&format!(".{}", format.extension())))
        .ok_or_else(|| ToolError::Unpack {
            tool: tool.clone(),
            version: version.clone(),
            reason: format!("{} is neither a .tar.gz nor a .zip", locked.url),
        })?;
    urepo_sys::place_folder(sys, folder, |staging| {
        unpack(sys, &bytes, format, staging).map_err(|error| match error {
            UnpackError::Archive(reason) => ToolError::Unpack {
                tool: tool.clone(),
                version: version.clone(),
                reason,
            },
            UnpackError::Sys(error) => ToolError::Sys(error),
        })
    })
}

/// Writes the contents of `bytes` under `into`, which exists.
pub(crate) fn unpack(
    sys: &dyn Sys,
    bytes: &[u8],
    format: ArchiveFormat,
    into: &Path,
) -> Result<(), UnpackError> {
    match format {
        ArchiveFormat::TarGz => unpack_tar(sys, bytes, into),
        ArchiveFormat::Zip => unpack_zip(sys, bytes, into),
    }
}

/// Upper bound on the initial buffer pre-allocation for a single archive entry
/// so a malformed archive header cannot trigger an oversized allocation.
const MAX_PREALLOC: usize = 16 * 1024 * 1024;

fn unpack_tar(sys: &dyn Sys, bytes: &[u8], into: &Path) -> Result<(), UnpackError> {
    let mut archive = tar::Archive::new(GzDecoder::new(bytes));
    for entry in archive.entries()? {
        let mut entry = entry?;
        let relative = safe_path(&entry.path()?)?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let path = into.join(&relative);
        let kind = entry.header().entry_type();
        match kind {
            EntryType::Directory => sys.create_folder(&path)?,
            EntryType::Regular | EntryType::Continuous => {
                let executable = entry.header().mode()? & 0o111 != 0;
                let hint = usize::try_from(entry.size())
                    .unwrap_or(MAX_PREALLOC)
                    .min(MAX_PREALLOC);
                let mut contents = Vec::with_capacity(hint);
                entry.read_to_end(&mut contents)?;
                write_file(sys, &path, &contents, executable)?;
            }
            EntryType::Symlink => {
                let target = entry
                    .link_name()?
                    .ok_or_else(|| {
                        UnpackError::Archive(format!("{} links nowhere", relative.display()))
                    })?
                    .into_owned();
                check_link(&relative, &target)?;
                make_parent(sys, &path)?;
                sys.link(&target, &path)?;
            }
            EntryType::Link => {
                let target = entry.link_name()?.ok_or_else(|| {
                    UnpackError::Archive(format!("{} links nowhere", relative.display()))
                })?;
                let original = into.join(safe_path(&target)?);
                make_parent(sys, &path)?;
                sys.copy(&original, &path)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn unpack_zip(sys: &dyn Sys, bytes: &[u8], into: &Path) -> Result<(), UnpackError> {
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index)?;
        let name = file
            .enclosed_name()
            .ok_or_else(|| UnpackError::Archive("an entry leaves its folder".to_owned()))?;
        let path = into.join(safe_path(&name)?);
        if file.is_dir() {
            sys.create_folder(&path)?;
            continue;
        }
        let executable = file.unix_mode().is_some_and(|mode| mode & 0o111 != 0);
        let hint = usize::try_from(file.size())
            .unwrap_or(MAX_PREALLOC)
            .min(MAX_PREALLOC);
        let mut contents = Vec::with_capacity(hint);
        file.read_to_end(&mut contents)?;
        write_file(sys, &path, &contents, executable)?;
    }
    Ok(())
}

fn write_file(
    sys: &dyn Sys,
    path: &Path,
    contents: &[u8],
    executable: bool,
) -> Result<(), UnpackError> {
    if sys.write_new(path, contents)? == Created::Existed {
        return Err(UnpackError::Archive(format!(
            "{} appears twice",
            path.display()
        )));
    }
    if executable {
        sys.set_executable(path, true)?;
    }
    Ok(())
}

fn make_parent(sys: &dyn Sys, path: &Path) -> Result<(), UnpackError> {
    if let Some(parent) = path.parent() {
        sys.create_folder(parent)?;
    }
    Ok(())
}

/// The path without its `.` components, refusing one that is absolute or
/// climbs with `..`.
fn safe_path(path: &Path) -> Result<PathBuf, UnpackError> {
    crate::model::relative_path::safe_relative(path)
        .ok_or_else(|| UnpackError::Archive(format!("{} leaves its folder", path.display())))
}

/// Refuses a symbolic link at `link` whose `target` is absolute or reaches
/// outside the unpacked folder.
fn check_link(link: &Path, target: &Path) -> Result<(), UnpackError> {
    let mut depth = link.components().count().saturating_sub(1);
    for component in target.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => {
                return Err(UnpackError::Archive(format!(
                    "{} links to {}, outside its folder",
                    link.display(),
                    target.display()
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_may_climb_inside_the_folder_and_not_out_of_it() {
        let link = Path::new("node/bin/npm");
        assert!(check_link(link, Path::new("../lib/npm/bin/npm-cli.js")).is_ok());
        assert!(check_link(link, Path::new("../../../escape")).is_err());
        assert!(check_link(link, Path::new("/etc/passwd")).is_err());
    }

    #[test]
    fn a_path_that_climbs_is_refused() {
        assert!(safe_path(Path::new("a/../../b")).is_err());
        assert!(safe_path(Path::new("/b")).is_err());
        assert_eq!(
            safe_path(Path::new("./a/b")).expect("a plain path"),
            PathBuf::from("a/b")
        );
    }
}
