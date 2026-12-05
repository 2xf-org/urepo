//! Reading the archives of tools, checking them, and unpacking them.
//!
//! An archive is a `.tar.gz`, or a `.zip`. It is read whole into memory, and
//! written through [`Sys`], so an unpacked tool is files, executable bits,
//! and symbolic links. An archive that climbs out of its folder, or links
//! outside it, is refused. An address that starts with `file://` is read
//! from the disk.

use std::io::{Cursor, Read};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use sha2::{Digest as _, Sha256};
use tar::EntryType;
use urepo_sys::{Created, Method, Request, Sys};
use zip::ZipArchive;

use crate::tool::error::ToolError;

/// The largest buffer that one entry of an archive gets before it is read,
/// so that a damaged header cannot ask for more memory.
const MOST_AT_ONCE: usize = 16 * 1024 * 1024;

/// One tool at one version, for the words of an error.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Named<'a> {
    /// The tool.
    pub(crate) tool: &'a str,
    /// Its version.
    pub(crate) version: &'a str,
}

impl Named<'_> {
    fn download(self, url: &str, reason: impl Into<String>) -> ToolError {
        ToolError::Download {
            tool: self.tool.to_owned(),
            version: self.version.to_owned(),
            url: url.to_owned(),
            reason: reason.into(),
        }
    }

    fn unpack(self, reason: impl Into<String>) -> ToolError {
        ToolError::Unpack {
            tool: self.tool.to_owned(),
            version: self.version.to_owned(),
            reason: reason.into(),
        }
    }
}

/// The SHA-256 checksum of `bytes`, in lower case hexadecimal.
#[must_use]
pub(crate) fn checksum(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// The whole file at `url`, or `None` when it is not there.
///
/// # Errors
///
/// [`ToolError::Download`] when the server answers anything but 200 or 404,
/// or the network fails.
pub(crate) async fn get(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
) -> Result<Option<Vec<u8>>, ToolError> {
    if let Some(path) = url.strip_prefix("file://") {
        return match sys.read(Path::new(path)) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
            Err(error) => Err(named.download(url, error.to_string())),
        };
    }
    let request = Request {
        method: Method::Get,
        url: url.to_owned(),
        headers: vec![("User-Agent".to_owned(), "urepo".to_owned())],
        body: Vec::new(),
    };
    match sys.http(request).await {
        Ok(response) if response.status == 200 => Ok(Some(response.body)),
        Ok(response) if response.status == 404 => Ok(None),
        Ok(response) => {
            Err(named.download(url, format!("the server answered {}", response.status)))
        }
        Err(error) => Err(named.download(url, error.to_string())),
    }
}

/// The whole file at `url`.
///
/// # Errors
///
/// [`ToolError::Download`] when it is not there, or cannot be read.
pub(crate) async fn download(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
) -> Result<Vec<u8>, ToolError> {
    get(sys, named, url)
        .await?
        .ok_or_else(|| named.download(url, "it is not there"))
}

/// Downloads the archive at `url`, checks it against `expected`, and unpacks
/// it into `folder`, through a folder beside it that is renamed into place.
/// So a stopped install leaves no tool or a whole one, and of two installs
/// at the same time, one renames first and the other finds the folder there.
///
/// # Errors
///
/// When the archive cannot be downloaded, does not match, or cannot be
/// unpacked. Nothing is written then.
pub(crate) async fn install(
    sys: &dyn Sys,
    named: Named<'_>,
    url: &str,
    expected: &str,
    folder: &Path,
) -> Result<Created, ToolError> {
    let bytes = download(sys, named, url).await?;
    if checksum(&bytes) != expected {
        return Err(ToolError::Mismatch {
            tool: named.tool.to_owned(),
            version: named.version.to_owned(),
            url: url.to_owned(),
        });
    }
    let zip = url.ends_with(".zip");
    urepo_sys::place_folder(sys, folder, |staging| {
        if zip {
            unpack_zip(sys, named, &bytes, staging)
        } else {
            unpack_tar(sys, named, &bytes, staging)
        }
    })
}

/// Writes the entries of the `.tar.gz` `bytes` below `into`.
fn unpack_tar(sys: &dyn Sys, named: Named<'_>, bytes: &[u8], into: &Path) -> Result<(), ToolError> {
    let damaged = |error: std::io::Error| named.unpack(error.to_string());
    let mut archive = tar::Archive::new(GzDecoder::new(bytes));
    for entry in archive.entries().map_err(damaged)? {
        let mut entry = entry.map_err(damaged)?;
        let relative = safe(named, &entry.path().map_err(damaged)?)?;
        if relative.as_os_str().is_empty() {
            continue;
        }
        let path = into.join(&relative);
        match entry.header().entry_type() {
            EntryType::Directory => sys.create_folder(&path)?,
            EntryType::Regular | EntryType::Continuous => {
                let executable = entry.header().mode().map_err(damaged)? & 0o111 != 0;
                let size = usize::try_from(entry.size()).unwrap_or(MOST_AT_ONCE);
                let mut contents = Vec::with_capacity(size.min(MOST_AT_ONCE));
                entry.read_to_end(&mut contents).map_err(damaged)?;
                write(sys, named, &path, &contents, executable)?;
            }
            EntryType::Symlink => {
                let target = entry
                    .link_name()
                    .map_err(damaged)?
                    .ok_or_else(|| named.unpack(format!("{} links nowhere", relative.display())))?
                    .into_owned();
                check_link(named, &relative, &target)?;
                make_parent(sys, &path)?;
                sys.link(&target, &path)?;
            }
            EntryType::Link => {
                let target = entry
                    .link_name()
                    .map_err(damaged)?
                    .ok_or_else(|| named.unpack(format!("{} links nowhere", relative.display())))?;
                let original = into.join(safe(named, &target)?);
                make_parent(sys, &path)?;
                sys.copy(&original, &path)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Writes the entries of the `.zip` `bytes` below `into`.
fn unpack_zip(sys: &dyn Sys, named: Named<'_>, bytes: &[u8], into: &Path) -> Result<(), ToolError> {
    let damaged = |error: zip::result::ZipError| named.unpack(error.to_string());
    let mut archive = ZipArchive::new(Cursor::new(bytes)).map_err(damaged)?;
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).map_err(damaged)?;
        let name = file
            .enclosed_name()
            .ok_or_else(|| named.unpack("an entry leaves its folder"))?;
        let path = into.join(safe(named, &name)?);
        if file.is_dir() {
            sys.create_folder(&path)?;
            continue;
        }
        let executable = file.unix_mode().is_some_and(|mode| mode & 0o111 != 0);
        let size = usize::try_from(file.size()).unwrap_or(MOST_AT_ONCE);
        let mut contents = Vec::with_capacity(size.min(MOST_AT_ONCE));
        file.read_to_end(&mut contents)
            .map_err(|error| named.unpack(error.to_string()))?;
        write(sys, named, &path, &contents, executable)?;
    }
    Ok(())
}

fn write(
    sys: &dyn Sys,
    named: Named<'_>,
    path: &Path,
    contents: &[u8],
    executable: bool,
) -> Result<(), ToolError> {
    make_parent(sys, path)?;
    if sys.write_new(path, contents)? == Created::Existed {
        return Err(named.unpack(format!("{} is in it twice", path.display())));
    }
    if executable {
        sys.set_executable(path, true)?;
    }
    Ok(())
}

fn make_parent(sys: &dyn Sys, path: &Path) -> Result<(), ToolError> {
    if let Some(parent) = path.parent() {
        sys.create_folder(parent)?;
    }
    Ok(())
}

/// `path` without its `.` names, or an error when it is absolute or climbs
/// with `..`.
fn safe(named: Named<'_>, path: &Path) -> Result<PathBuf, ToolError> {
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(name) => safe.push(name),
            Component::CurDir => {}
            _ => return Err(named.unpack(format!("{} leaves its folder", path.display()))),
        }
    }
    Ok(safe)
}

/// Refuses a symbolic link at `link` whose `target` is absolute or reaches
/// outside the unpacked folder.
fn check_link(named: Named<'_>, link: &Path, target: &Path) -> Result<(), ToolError> {
    let mut depth = link.components().count().saturating_sub(1);
    for component in target.components() {
        match component {
            Component::Normal(_) => depth += 1,
            Component::CurDir => {}
            Component::ParentDir if depth > 0 => depth -= 1,
            _ => {
                return Err(named.unpack(format!(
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

    const NAMED: Named<'static> = Named {
        tool: "node",
        version: "24.18.0",
    };

    #[test]
    fn a_link_may_climb_inside_the_folder_and_not_out_of_it() {
        let link = Path::new("node/bin/npm");
        assert!(check_link(NAMED, link, Path::new("../lib/npm/bin/npm-cli.js")).is_ok());
        assert!(check_link(NAMED, link, Path::new("../../../escape")).is_err());
        assert!(check_link(NAMED, link, Path::new("/etc/passwd")).is_err());
    }

    #[test]
    fn a_path_that_climbs_is_refused() {
        assert!(safe(NAMED, Path::new("a/../../b")).is_err());
        assert!(safe(NAMED, Path::new("/b")).is_err());
        assert_eq!(
            safe(NAMED, Path::new("./a/b")).expect("a plain path"),
            PathBuf::from("a/b")
        );
    }

    #[test]
    fn the_checksum_is_sha256() {
        assert_eq!(
            checksum(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}
