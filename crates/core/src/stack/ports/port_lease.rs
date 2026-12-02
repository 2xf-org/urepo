//! A worktree's block of host ports, leased by creating a file.
//!
//! The machine's blocks come from 20000 to 32735, in 199 blocks of 64. That
//! range lies above the registered services that developers run and below
//! 32768, where Linux starts handing out ports to outgoing connections, so a
//! leased port is not taken by a connection that happens to be open.
//!
//! The lease of the block that starts at port `p` is the file `p.lease` under
//! `~/.urepo/ports`, created with [`Sys::write_new`], so of two worktrees
//! that race for one block one creates the file and the other finds it. The
//! file names the worktree, so a lease whose worktree is gone is visible as
//! stale. urepo never removes a lease: a removal and a creation cannot be
//! made one step, and a worktree that took a block back could take it from a
//! worktree that had just leased it.
//!
//! A worktree takes the lowest block that is its own or free. Two runs of one
//! worktree walk the same blocks in the same order, so they end on one block,
//! and a run that is killed after creating its lease leaves the one lease the
//! next run finds first.

use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, value};
use urepo_sys::{Created, Error, Kind, Sys};

use crate::machine_state;
use crate::stack::stack_error::StackError;
use crate::stack::worktree::Worktree;

/// The first port of the first block.
pub(crate) const FIRST_PORT: u16 = 20_000;

/// How many ports a block holds.
pub(crate) const BLOCK_SIZE: u16 = 64;

/// How many blocks the machine has.
const BLOCKS: u16 = 199;

/// The file extension of a lease.
const EXTENSION: &str = "lease";

/// A lease file that names its worktree.
struct Lease {
    path: PathBuf,
    first: u16,
    /// The worktree's folder; `None` when the file is not a lease of urepo.
    worktree: Option<PathBuf>,
}

/// The first port of the block that `worktree` leases, leasing one when it
/// has none.
///
/// # Errors
///
/// [`StackError::NoFreeBlock`] when every block is leased to a worktree, and
/// the world's refusals.
pub(crate) fn acquire(sys: &dyn Sys, worktree: &Worktree) -> Result<u16, StackError> {
    let folder = machine_state::port_leases(sys)?;
    let leases = read_all(sys, &folder)?;
    if let Some(own) = leases
        .iter()
        .find(|lease| lease.worktree.as_deref() == Some(worktree.folder.as_path()))
    {
        return Ok(own.first);
    }
    let text = text_of(worktree);
    for index in 0..BLOCKS {
        let first = FIRST_PORT + index * BLOCK_SIZE;
        let path = folder.join(format!("{first}.{EXTENSION}"));
        match sys.write_new(&path, text.as_bytes())? {
            Created::New => return Ok(first),
            Created::Existed => {
                if holder(sys, &path)?.as_deref() == Some(worktree.folder.as_path()) {
                    return Ok(first);
                }
            }
        }
    }
    let leases = read_all(sys, &folder)?;
    let mut stale = Vec::new();
    for lease in leases {
        let gone = match &lease.worktree {
            Some(worktree) => sys.metadata(worktree)?.is_none(),
            None => false,
        };
        if gone {
            stale.push(lease.path);
        }
    }
    Err(StackError::NoFreeBlock { stale })
}

/// The text of the lease that `worktree` writes.
fn text_of(worktree: &Worktree) -> String {
    let mut document = DocumentMut::new();
    document["worktree"] = value(worktree.folder.to_string_lossy().as_ref());
    document["identifier"] = value(worktree.identifier.as_str());
    document.to_string()
}

/// Every lease in `folder`, which is empty when nothing was ever leased.
fn read_all(sys: &dyn Sys, folder: &Path) -> Result<Vec<Lease>, StackError> {
    let entries = match sys.list(folder) {
        Ok(entries) => entries,
        Err(Error::NotFound { .. }) => return Ok(Vec::new()),
        Err(error) => return Err(error.into()),
    };
    let mut leases = Vec::new();
    for entry in entries.iter().filter(|entry| entry.kind == Kind::File) {
        let Some(first) = entry
            .name
            .strip_suffix(&format!(".{EXTENSION}"))
            .and_then(|stem| stem.parse().ok())
        else {
            continue;
        };
        let path = folder.join(&entry.name);
        let worktree = holder(sys, &path)?;
        leases.push(Lease {
            path,
            first,
            worktree,
        });
    }
    Ok(leases)
}

/// The worktree a lease file names, or `None` when it names none or is gone.
fn holder(sys: &dyn Sys, path: &Path) -> Result<Option<PathBuf>, StackError> {
    let bytes = match sys.read(path) {
        Ok(bytes) => bytes,
        Err(Error::NotFound { .. }) => return Ok(None),
        Err(error) => return Err(error.into()),
    };
    let Ok(document) = String::from_utf8_lossy(&bytes).parse::<DocumentMut>() else {
        return Ok(None);
    };
    Ok(document
        .get("worktree")
        .and_then(|item| item.as_str())
        .map(PathBuf::from))
}
