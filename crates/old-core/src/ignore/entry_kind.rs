//! Whether a path names a file or a folder, which ignore rules ending in `/` need.

/// Whether a path names a folder, which rules ending in `/` need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// A file or a link.
    File,
    /// A folder.
    Folder,
}
