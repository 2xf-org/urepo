//! The kept files of a build in the bucket of `[cache]`, so a machine that
//! did not make a build can deploy it.
//!
//! Each file lives once in the bucket, as `builds/files/<hash of its
//! bytes>`. A build is `builds/<name>`, with the name that the cache gives
//! it: the list of its files, each with
//! its path from the root of the repository, the hash of its bytes, and its
//! executable bit, or the target of a link.

use std::path::Path;

use serde::{Deserialize, Serialize};
use urepo_api::{Bucket, Build, ExtensionError};
use urepo_sys::{Found, Put, Sys, partial, place_folder};

use crate::deploy::build::local::machine;
use crate::files;
use crate::hash;

/// One kept file of a build.
#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Kept {
    /// The path from the root of the repository.
    path: String,
    /// The hash of the bytes of a file, or `None` for a link.
    file: Option<String>,
    /// Whether a file has its executable bit set.
    executable: bool,
    /// The target of a link, or `None` for a file.
    link: Option<String>,
}

/// The name of the list of the files of the build named `name`.
fn list_name(name: &str) -> String {
    format!("builds/{name}")
}

/// The name of the file whose bytes have the hash `hash`.
fn file_name(hash: &str) -> String {
    format!("builds/files/{hash}")
}

/// Puts each file of the build in `folder`, its kept files and its
/// `{context}`, in `bucket`, then the list of them, so a list is there only
/// when each of its files is.
///
/// # Errors
///
/// When a file cannot be read, or the bucket does not keep it.
pub(crate) async fn put(
    sys: &dyn Sys,
    bucket: &dyn Bucket,
    folder: &Path,
    name: &str,
    build: &Build,
) -> Result<(), ExtensionError> {
    let mut list = Vec::new();
    for path in files::below(sys, folder).map_err(machine)? {
        let shown = path.to_string_lossy().replace('\\', "/");
        match sys.look_below(folder, &path).map_err(machine)? {
            Some(Found::File { mode }) => {
                let mut bytes = Vec::new();
                sys.read_below(folder, &path, &mut |piece| bytes.extend_from_slice(piece))
                    .map_err(machine)?;
                let executable = mode & 0o111 != 0;
                let hash = hash::bytes(&bytes);
                bucket
                    .put(&file_name(&hash), &bytes)
                    .await
                    .map_err(|error| unkept(build, &error))?;
                list.push(Kept {
                    path: shown,
                    file: Some(hash),
                    executable,
                    link: None,
                });
            }
            Some(Found::Link { target }) => list.push(Kept {
                path: shown,
                file: None,
                executable: false,
                link: Some(target.to_string_lossy().into_owned()),
            }),
            Some(Found::Other) => {
                return Err(machine(urepo_sys::Error::File {
                    action: "keep",
                    path: folder.join(&path),
                    reason: "it is a FIFO, a socket, or a device, which urepo never opens"
                        .to_owned(),
                }));
            }
            Some(Found::Folder { .. }) | None => {}
        }
    }
    let bytes = serde_json::to_vec(&list).expect("a list of files is JSON");
    bucket
        .put(&list_name(name), &bytes)
        .await
        .map_err(|error| unkept(build, &error))
}

/// Places the kept files of the build named `name` from `bucket` in
/// `folder`, and says whether the bucket had them. A file whose bytes are
/// not those of the list is not placed.
///
/// # Errors
///
/// When the bucket does not answer, or a file cannot be written.
pub(crate) async fn get(
    sys: &dyn Sys,
    bucket: &dyn Bucket,
    folder: &Path,
    name: &str,
) -> Result<bool, ExtensionError> {
    let Some(bytes) = bucket.get(&list_name(name)).await? else {
        return Ok(false);
    };
    let Ok(list) = serde_json::from_slice::<Vec<Kept>>(&bytes) else {
        return Ok(false);
    };
    let mut fetched: Vec<(Kept, Vec<u8>)> = Vec::new();
    for kept in list {
        let bytes = match &kept.file {
            Some(hash) => match bucket.get(&file_name(hash)).await? {
                Some(bytes) if &hash::bytes(&bytes) == hash => bytes,
                _ => return Ok(false),
            },
            None => Vec::new(),
        };
        fetched.push((kept, bytes));
    }
    if sys.metadata(folder).map_err(machine)?.is_some() {
        sys.remove(folder).map_err(machine)?;
    }
    place_folder(sys, folder, |placed| {
        for (kept, bytes) in &fetched {
            let path = Path::new(&kept.path);
            match &kept.link {
                Some(target) => sys.put_below(
                    placed,
                    path,
                    Put::Link {
                        target: Path::new(target),
                    },
                )?,
                None => {
                    let from = partial(&placed.join("file"), sys.random());
                    sys.write_new(&from, bytes)?;
                    let mode = if kept.executable { 0o755 } else { 0o644 };
                    let put = sys.put_below(placed, path, Put::File { from: &from, mode });
                    sys.remove(&from)?;
                    put?;
                }
            }
        }
        Ok::<(), urepo_sys::Error>(())
    })
    .map_err(machine)?;
    Ok(true)
}

/// The bucket did not keep a file of `build`.
fn unkept(build: &Build, error: &ExtensionError) -> ExtensionError {
    ExtensionError::new(format!(
        "the bucket of [cache] did not keep the build of {} at {}, so no other machine can deploy it: {error}\n  fix: check bucket and endpoint in [cache] of urepo.toml, then deploy again",
        build.project,
        build.commit.short()
    ))
}
