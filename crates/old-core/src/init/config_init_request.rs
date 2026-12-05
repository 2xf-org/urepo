//! What `urepo config init` is asked to do.

use crate::init::file_to_write::FileToWrite;
use crate::model::{DryRun, StoreCredentials, Version};

/// The arguments of [`workspace`](crate::init::workspace).
pub struct ConfigInitRequest<'call> {
    /// The workspace's name, or `None` for the folder's own name.
    pub name: Option<&'call str>,
    /// The version of the running `urepo`, which the root file pins.
    pub version: &'call Version,
    /// How the jobs of continuous integration reach the store's bucket,
    /// which the root file records when it is not the default.
    pub credentials: StoreCredentials,
    /// Other files to write, which an extension generates. A file that
    /// exists is left alone.
    pub files: &'call [FileToWrite],
    /// What the person does before the first of `files` works, one sentence
    /// each, which the view repeats when it writes that file.
    pub setup: &'call [String],
    /// Whether to write.
    pub dry_run: DryRun,
}
