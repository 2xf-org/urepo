//! What `urepo config init` is asked to do.

use crate::init::file_to_write::FileToWrite;
use crate::model::DryRun;
use crate::model::Version;

/// The arguments of [`workspace`](crate::init::workspace).
pub struct ConfigInitRequest<'call> {
    /// The workspace's name, or `None` for the folder's own name.
    pub name: Option<&'call str>,
    /// The version of the running `urepo`, which the root file pins.
    pub version: &'call Version,
    /// Other files to write, such as the `urepo` script. A file that exists is
    /// left alone.
    pub files: &'call [FileToWrite],
    /// Whether to write.
    pub dry_run: DryRun,
}
