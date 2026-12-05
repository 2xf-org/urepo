//! The stand-ins of the programs of pinned tools, and how a test installs
//! them. They belong to track L, which has no stand-in yet.

use std::path::Path;

use crate::support::Repo;

/// The programs.
pub(super) const PROGRAMS: &[&str] = &[];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[];

/// What the programs do beside their log.
pub(super) const BEHAVIOUR: &str = "";

/// `urepo install` in `home`, which must pass.
pub(crate) fn install_in(repo: &Repo, home: &Path) {
    let home = home.display().to_string();
    let run = repo.urepo_with(&["install"], &[("HOME", &home)]);
    assert_eq!(run.status, 0, "{}", run.both());
}
