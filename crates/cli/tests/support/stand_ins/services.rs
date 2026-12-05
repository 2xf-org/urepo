//! The stand-ins of the programs that start local services. They belong to
//! track S, which has none yet. A program can also be in the list of
//! another track, such as `docker`.

/// The programs.
pub(super) const PROGRAMS: &[&str] = &[];

/// What a program prints when it fails, by its program and first word.
pub(super) const FAILURES: &[(&str, &str)] = &[];

/// What the programs do beside their log.
pub(super) const BEHAVIOUR: &str = "";
