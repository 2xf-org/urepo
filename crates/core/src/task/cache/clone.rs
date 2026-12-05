//! What tells one clone of a repository from another at the same path: a
//! random name that urepo writes in the git folder of the clone the first
//! time that it keeps a record there. A new clone has a new git folder, so
//! it starts with no record.

use std::path::{Path, PathBuf};

use urepo_sys::{Created, Error, Kind, Sys};

/// The file in the git folder that holds the name of the clone.
const FILE: &str = "urepo-clone";

/// The name of the clone that holds `root`, or `None` when no git folder
/// is at `root` or above it.
///
/// # Errors
///
/// When the git folder cannot be read, or the name cannot be written or
/// read back.
pub(crate) fn name(sys: &dyn Sys, root: &Path) -> urepo_sys::Result<Option<String>> {
    let Some(git) = git_folder(sys, root)? else {
        return Ok(None);
    };
    let path = git.join(FILE);
    let made = format!("{:016x}{:016x}", sys.random(), sys.random());
    if sys.write_new(&path, made.as_bytes())? == Created::New {
        return Ok(Some(made));
    }
    let bytes = sys.read(&path)?;
    let text = String::from_utf8_lossy(&bytes);
    let name = text.trim();
    if name.len() == made.len() && name.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        Ok(Some(name.to_owned()))
    } else {
        Err(Error::File {
            action: "read",
            path,
            reason: "it does not hold the name of a clone".to_owned(),
        })
    }
}

/// The git folder of the repository that holds `root`: the nearest `.git`
/// folder at `root` or above it, or the folder that a `.git` file names,
/// as in a worktree.
fn git_folder(sys: &dyn Sys, root: &Path) -> urepo_sys::Result<Option<PathBuf>> {
    for folder in root.ancestors() {
        let dot_git = folder.join(".git");
        match sys.metadata(&dot_git)?.map(|metadata| metadata.kind) {
            Some(Kind::Folder) => return Ok(Some(dot_git)),
            Some(Kind::File) => {
                let bytes = sys.read(&dot_git)?;
                let text = String::from_utf8_lossy(&bytes);
                let named = text
                    .lines()
                    .find_map(|line| line.strip_prefix("gitdir:"))
                    .map(str::trim)
                    .ok_or_else(|| Error::File {
                        action: "read",
                        path: dot_git.clone(),
                        reason: "it names no git folder".to_owned(),
                    })?;
                return Ok(Some(folder.join(named)));
            }
            _ => {}
        }
    }
    Ok(None)
}
