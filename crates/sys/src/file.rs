//! What file calls return.

use crate::clock::Timestamp;

/// Whether [`Sys::write_new`](crate::Sys::write_new) made the file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Created {
    /// The file is new and holds the bytes that were given.
    New,
    /// An entry already had the path, and it is unchanged.
    Existed,
}

/// What kind of entry a path holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// A regular file.
    File,
    /// A folder.
    Folder,
    /// A symbolic link.
    Link,
}

/// One entry of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// The name of the entry in its folder.
    pub name: String,
    /// What the entry is.
    pub kind: Kind,
}

/// What is known about an entry without reading it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Metadata {
    /// What the entry is.
    pub kind: Kind,
    /// The size of a file in bytes, and zero for anything else.
    pub size: u64,
    /// Whether a file has its executable bit set.
    pub executable: bool,
    /// When the entry last changed.
    pub modified: Timestamp,
}

/// The permission bits that urepo keeps of a file: read, write, and
/// execute for the owner, the group, and others.
pub const MODE_BITS: u32 = 0o777;

/// What [`Sys::look_below`](crate::Sys::look_below) finds at a path, read
/// without following a symbolic link and without opening a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    /// A regular file.
    File {
        /// Its permission bits, as [`MODE_BITS`] masks them.
        mode: u32,
    },
    /// A symbolic link.
    Link {
        /// Its target, as the link writes it.
        target: std::path::PathBuf,
    },
    /// A folder.
    Folder {
        /// Its entries, sorted by name.
        entries: Vec<Entry>,
        /// Its permission bits, as [`MODE_BITS`] masks them.
        mode: u32,
    },
    /// A FIFO, a socket, or a device. urepo never opens one.
    Other,
}

/// What [`Sys::put_below`](crate::Sys::put_below) puts at a path.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Put<'put> {
    /// A regular file with the bytes of the file `from`.
    File {
        /// The file to copy, as an absolute path that no link leads into.
        from: &'put std::path::Path,
        /// Its permission bits, as [`MODE_BITS`] masks them.
        mode: u32,
    },
    /// A symbolic link.
    Link {
        /// Its target, as the link writes it.
        target: &'put std::path::Path,
    },
}
