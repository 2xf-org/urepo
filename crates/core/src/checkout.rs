//! What a command read of one repository. Each folder of the core opens its
//! own parts from it, so the command joins them with one line each.

use std::path::Path;

use urepo_api::{Config, Extensions, Project};
use urepo_sys::Sys;

/// One repository, as the command read it.
#[derive(Clone, Copy)]
pub struct Checkout<'checkout> {
    /// What touches the machine.
    pub sys: &'checkout dyn Sys,
    /// The folder of `urepo.toml`.
    pub root: &'checkout Path,
    /// `~/.urepo`, which holds the cache of this machine.
    pub home: &'checkout Path,
    /// The file.
    pub config: &'checkout Config,
    /// The files of the repository, from the root.
    pub files: &'checkout [String],
    /// The files that git tracks, from the root.
    pub tracked: &'checkout [String],
    /// The projects.
    pub projects: &'checkout [Project],
    /// The extensions.
    pub extensions: &'checkout Extensions,
}
