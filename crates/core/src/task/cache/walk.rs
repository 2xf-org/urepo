//! The files of the outputs of a task on the disk, read in pieces with no
//! link followed and nothing but a regular file opened.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use urepo_api::path::join;
use urepo_sys::{Found, Sys};

use crate::task::cache::entry::{Piece, Pieces};

/// The outputs of a task as a walk found them.
#[derive(Debug, Default)]
pub(crate) struct Walked {
    /// Each file and link, by its path from the folder of the project.
    pub(crate) files: Pieces,
    /// Each folder in the outputs, by its path from the folder of the
    /// project, with its permission bits.
    pub(crate) folders: BTreeMap<String, u32>,
}

/// Why a walk stopped: what is at `path`, a path from the folder of the
/// project, is not something that urepo keeps or reads.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Stopped {
    /// The path, from the folder of the project.
    pub(crate) path: String,
}

/// Walks `outputs` of the project in the folder `project` below `root`, and
/// reads each file to know its hash.
///
/// # Errors
///
/// The first path that urepo cannot read or keep: a name on the way that
/// is a link, a folder that holds a folder of git, a FIFO, a socket, or a
/// device, a link whose target is not UTF-8, or a file that cannot be read.
pub(crate) fn walk(
    sys: &dyn Sys,
    root: &Path,
    project: &str,
    outputs: &[String],
) -> Result<Walked, Stopped> {
    let mut walked = Walked::default();
    let mut paths: Vec<String> = outputs.iter().rev().cloned().collect();
    while let Some(path) = paths.pop() {
        let stopped = || Stopped { path: path.clone() };
        let at = PathBuf::from(join(project, &path));
        let piece = match sys.look_below(root, &at).map_err(|_| stopped())? {
            None => continue,
            Some(Found::Folder { entries, mode }) => {
                if let Some(git) = entries
                    .iter()
                    .find(|entry| entry.name.eq_ignore_ascii_case(".git"))
                {
                    return Err(Stopped {
                        path: join(&path, &git.name),
                    });
                }
                // The temporary file of a write that was stopped is neither the task's nor a restore's.
                paths.extend(
                    entries
                        .iter()
                        .rev()
                        .filter(|entry| !urepo_sys::is_partial(&entry.name))
                        .map(|entry| join(&path, &entry.name)),
                );
                walked.folders.insert(path, mode);
                continue;
            }
            Some(Found::Other) => return Err(stopped()),
            Some(Found::Link { target }) => Piece::Link {
                target: target.to_str().ok_or_else(stopped)?.to_owned(),
            },
            Some(Found::File { .. }) => match look(sys, root, &at) {
                Ok(Some((hash, mode))) => Piece::File { hash, mode },
                Ok(None) => continue,
                Err(_) => return Err(stopped()),
            },
        };
        walked.files.insert(path, piece);
    }
    Ok(walked)
}

/// The file or the link at `path`, a path from the folder of the project
/// `project` below `root`, as it is now, or `None` when nothing is there.
///
/// # Errors
///
/// When something else is there, or it cannot be read.
pub(crate) fn piece(
    sys: &dyn Sys,
    root: &Path,
    project: &str,
    path: &str,
) -> Result<Option<Piece>, Stopped> {
    let stopped = || Stopped {
        path: path.to_owned(),
    };
    let at = PathBuf::from(join(project, path));
    match sys.look_below(root, &at).map_err(|_| stopped())? {
        None => Ok(None),
        Some(Found::Link { target }) => Ok(Some(Piece::Link {
            target: target.to_str().ok_or_else(stopped)?.to_owned(),
        })),
        Some(Found::File { .. }) => Ok(look(sys, root, &at)
            .map_err(|_| stopped())?
            .map(|(hash, mode)| Piece::File { hash, mode })),
        Some(Found::Folder { .. } | Found::Other) => Err(stopped()),
    }
}

/// The hash and the permission bits of the regular file at `path` below
/// `root`, read in pieces, or `None` when nothing is there.
fn look(sys: &dyn Sys, root: &Path, path: &Path) -> urepo_sys::Result<Option<(String, u32)>> {
    let mut hasher = blake3::Hasher::new();
    let mode = sys.read_below(root, path, &mut |piece| {
        hasher.update(piece);
    })?;
    Ok(mode.map(|mode| (hasher.finalize().to_hex().to_string(), mode)))
}
