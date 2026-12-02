//! The images of every project, checked by the extension that builds them.

use urepo_sys::Sys;

use crate::check::check::{Check, CheckName, Findings};
use crate::check::configuration::project_checks::ProjectChecks;
use crate::model::Project;

/// The check of the images of `projects`, or `None` when no project has one.
/// A problem is written as `path:line: sentence`, the way the file checks
/// print theirs.
pub(crate) fn run(
    sys: &dyn Sys,
    checks: &dyn ProjectChecks,
    projects: &[&Project],
) -> Option<Check> {
    let mut findings = Findings::default();
    let mut any = false;
    for project in projects.iter().filter(|project| !project.images.is_empty()) {
        any = true;
        match checks.check(sys, project) {
            Ok(files) => {
                for file in files {
                    for problem in file.problems {
                        let place = problem.line.map_or_else(
                            || file.path.display().to_string(),
                            |line| format!("{}:{line}", file.path.display()),
                        );
                        findings.problem(format!("{place}: {}", problem.message));
                    }
                }
            }
            Err(error) => findings.problem(format!("{}: {error}", project.name)),
        }
    }
    any.then(|| findings.into_check(CheckName::Images))
}
