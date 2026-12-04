//! The check that each file an extension generates from the configuration
//! is the file the workspace holds.

use std::path::Path;

use urepo_sys::Sys;

use crate::check::check::{Check, CheckName, Findings};
use crate::init::FileToWrite;
use crate::model::relative_path;

/// The files an extension generates from the configuration.
#[derive(Clone, Copy, Debug)]
pub struct Generated<'call> {
    /// The command that writes the files, such as `urepo config workflows`.
    pub command: &'call str,
    /// The files, or why the extension cannot generate them.
    pub files: Result<&'call [FileToWrite], &'call str>,
}

/// Compares each generated file with the one under `root`. A file the
/// workspace lacks is no problem: the repository may not use it.
pub(crate) fn run(
    sys: &dyn Sys,
    root: &Path,
    generated: &Generated<'_>,
) -> urepo_sys::Result<Check> {
    let mut findings = Findings::default();
    match generated.files {
        Err(reason) => findings.problem(reason),
        Ok(files) => {
            for file in files {
                let full = root.join(&file.path);
                if sys.metadata(&full)?.is_some() && sys.read(&full)? != file.bytes {
                    findings.problem(format!(
                        "`{}` differs from what the configuration gives; run `{}`",
                        relative_path::slashed(&file.path),
                        generated.command
                    ));
                }
            }
        }
    }
    Ok(findings.into_check(CheckName::Generated))
}
