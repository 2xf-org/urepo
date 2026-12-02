//! The `urepo` script at the root of a repository.

/// The text of the `urepo` script, a POSIX `sh` script that downloads, verifies
/// and runs the release of `urepo` that `.urepo/urepo.toml` pins. There is no script
/// for Windows yet: a Windows machine runs it in a POSIX shell such as Git
/// Bash only where `urepo` is already installed.
pub const UREPO_SCRIPT: &str = include_str!("urepo.sh");
