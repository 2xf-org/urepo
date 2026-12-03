//! The values the configuration writes as text: archive formats, commits, sizes, versions,
//! hashes, the gates, and whether a command changes anything.

pub(super) mod archive_format;
pub(super) mod checksum;
pub(super) mod commit;
pub(super) mod dry_run;
pub(super) mod gate;
pub(super) mod hash;
pub(super) mod size;
pub(super) mod version;
