//! An ignore file, or a file git finds it through, that exists and cannot be
//! read.

use std::path::PathBuf;

use thiserror::Error;

/// An ignore file, or a file git finds it through, that exists and cannot be
/// read.
#[derive(Debug, Error)]
#[error("{source}")]
pub struct IgnoreFileError {
    /// The file.
    pub path: PathBuf,
    /// What the world reported.
    pub source: urepo_sys::Error,
}
