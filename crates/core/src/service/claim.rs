//! The claim of a block of ports by a worktree.
//!
//! Each claim is a file of `~/.urepo/ports` named `<block>.<generation>`,
//! which holds the root of the worktree that made it. The claim of a block
//! with the highest generation owns the block. A file appears whole or not
//! at all, and only when no file has its name, so two worktrees that take
//! one block at the same moment cannot both make its next generation. A
//! worktree keeps its block until `urepo down` gives it back, or until its
//! folder is gone. Then another worktree takes the block with the next
//! generation, and removes the older ones.

use std::collections::BTreeMap;
use std::ops::Range;
use std::path::Path;

use urepo_sys::{Created, Error, Kind, Sys};

use crate::hash;

/// The blocks of ports that worktrees claim.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Blocks {
    /// The first port of the first block.
    pub(crate) first: u16,
    /// How many ports a block holds.
    pub(crate) size: u16,
    /// How many blocks there are.
    pub(crate) count: u16,
}

/// 199 blocks of 64 ports from 20000 to 32735: above the ports of the
/// services that people run most, and below 32768, where Linux starts to
/// give ports to outgoing connections.
pub(crate) const BLOCKS: Blocks = Blocks {
    first: 20_000,
    size: 64,
    count: 199,
};

impl Blocks {
    /// The ports of block `block`.
    pub(crate) fn ports(self, block: u16) -> Range<u16> {
        let first = self.first + block * self.size;
        first..first + self.size
    }

    /// The block where the search of the worktree at `root` starts.
    fn start(self, root: &str) -> u16 {
        let digest = hash::bytes(root.as_bytes());
        let number = u32::from_str_radix(&digest[..8], 16).unwrap_or(0);
        u16::try_from(number % u32::from(self.count)).unwrap_or(0)
    }
}

/// The highest claim of one block.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Claim {
    generation: u64,
    /// The root of the worktree that made it.
    root: String,
}

/// What a worktree does next to have a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Plan {
    /// It owns this block.
    Owned(u16),
    /// It makes this generation of the claim of this block.
    Take {
        /// The block.
        block: u16,
        /// The generation of its new claim.
        generation: u64,
    },
    /// No block is free.
    Full,
}

/// The block that the worktree at `root` owns in `folder`, claimed now when
/// it owns none, or `None` when no block is free. The first `needed` ports
/// of a new block are ports that no program holds.
///
/// # Errors
///
/// When the claims cannot be read or written.
pub(crate) fn claim(
    sys: &dyn Sys,
    folder: &Path,
    blocks: Blocks,
    root: &str,
    needed: usize,
) -> Result<Option<u16>, Error> {
    // Each claim that is lost went to another worktree, so the attempts end.
    for _ in 0..=blocks.count {
        match plan(sys, folder, blocks, root, needed)? {
            Plan::Owned(block) => return Ok(Some(block)),
            Plan::Take { block, generation } => {
                if take(sys, folder, blocks, root, block, generation)? {
                    return Ok(Some(block));
                }
            }
            Plan::Full => return Ok(None),
        }
    }
    Ok(None)
}

/// Reads the claims of `folder`, and says what the worktree at `root` does
/// next to have a block whose first `needed` ports no program holds.
///
/// # Errors
///
/// When the claims cannot be read.
pub(crate) fn plan(
    sys: &dyn Sys,
    folder: &Path,
    blocks: Blocks,
    root: &str,
    needed: usize,
) -> Result<Plan, Error> {
    let claims = read(sys, folder, blocks)?;
    if let Some(block) = claims
        .iter()
        .find(|(_, claim)| claim.root == root)
        .map(|(block, _)| *block)
    {
        return Ok(Plan::Owned(block));
    }
    let start = blocks.start(root);
    for step in 0..blocks.count {
        let block = (start + step) % blocks.count;
        let generation = match claims.get(&block) {
            None => 0,
            Some(claim) if gone(sys, &claim.root)? => claim.generation + 1,
            Some(_) => continue,
        };
        let held = blocks
            .ports(block)
            .take(needed)
            .any(|port| sys.port_in_use(port));
        if !held {
            return Ok(Plan::Take { block, generation });
        }
    }
    Ok(Plan::Full)
}

/// Makes the claim of `plan` for the worktree at `root`, and says whether
/// the worktree owns the block now. When it does, the older claims of the
/// block are removed.
///
/// # Errors
///
/// When a claim cannot be written or read.
pub(crate) fn take(
    sys: &dyn Sys,
    folder: &Path,
    blocks: Blocks,
    root: &str,
    block: u16,
    generation: u64,
) -> Result<bool, Error> {
    let path = folder.join(format!("{block}.{generation}"));
    if sys.write_new(&path, root.as_bytes())? == Created::Existed {
        return Ok(false);
    }
    let owner = read(sys, folder, blocks)?.remove(&block);
    if owner
        .as_ref()
        .is_none_or(|owner| owner.generation != generation)
    {
        sys.remove(&path)?;
        return Ok(false);
    }
    for older in generations(sys, folder)?
        .into_iter()
        .filter(|(at, older)| *at == block && *older < generation)
    {
        sys.remove(&folder.join(format!("{}.{}", older.0, older.1)))?;
    }
    Ok(true)
}

/// Gives back each block that the worktree at `root` claims in `folder`, so
/// that another worktree can take it. A claim of another worktree stays.
///
/// # Errors
///
/// When the claims cannot be read or removed.
pub(crate) fn release(sys: &dyn Sys, folder: &Path, root: &str) -> Result<(), Error> {
    for (block, generation) in generations(sys, folder)? {
        let path = folder.join(format!("{block}.{generation}"));
        match sys.read(&path) {
            Ok(bytes) if bytes == root.as_bytes() => sys.remove(&path)?,
            Ok(_) | Err(Error::NotFound { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

/// The highest claim of each block that has one. A claim that is removed
/// while it is read is left out.
fn read(sys: &dyn Sys, folder: &Path, blocks: Blocks) -> Result<BTreeMap<u16, Claim>, Error> {
    let mut highest: BTreeMap<u16, u64> = BTreeMap::new();
    for (block, generation) in generations(sys, folder)? {
        if block < blocks.count {
            let entry = highest.entry(block).or_insert(generation);
            *entry = (*entry).max(generation);
        }
    }
    let mut claims = BTreeMap::new();
    for (block, generation) in highest {
        match sys.read(&folder.join(format!("{block}.{generation}"))) {
            Ok(bytes) => {
                let root = String::from_utf8_lossy(&bytes).into_owned();
                claims.insert(block, Claim { generation, root });
            }
            Err(Error::NotFound { .. }) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(claims)
}

/// The block and the generation of each claim file of `folder`.
fn generations(sys: &dyn Sys, folder: &Path) -> Result<Vec<(u16, u64)>, Error> {
    let entries = match sys.list(folder) {
        Ok(entries) => entries,
        Err(Error::NotFound { .. }) => return Ok(Vec::new()),
        Err(error) => return Err(error),
    };
    Ok(entries
        .into_iter()
        .filter(|entry| entry.kind == Kind::File)
        .filter_map(|entry| {
            let (block, generation) = entry.name.split_once('.')?;
            Some((block.parse().ok()?, generation.parse().ok()?))
        })
        .collect())
}

/// Whether the worktree at `root` is gone.
fn gone(sys: &dyn Sys, root: &str) -> Result<bool, Error> {
    Ok(sys.metadata(Path::new(root))?.is_none())
}
