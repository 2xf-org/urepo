//! The values the configuration writes as text: archive formats, commits, sizes, periods,
//! versions, hashes, windows, the gates, and whether a command changes anything.

pub(super) mod archive_format;
pub(super) mod checksum;
pub(super) mod commit;
pub(super) mod dry_run;
pub(super) mod gate;
pub(super) mod hash;
pub(super) mod period;
pub(super) mod size;
pub(super) mod version;
pub(super) mod window;
