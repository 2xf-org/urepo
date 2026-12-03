//! Rules that hold between files, checked once each file reads on its own.

use crate::config::files::extension_file::ExtensionFile;
use crate::config::files::project_file::ProjectFile;
use crate::config::files::release_file::ReleaseFile;
use crate::config::files::root_file::RootFile;
use crate::config::problem::{Problem, ProblemKind};
use crate::model::{ExtensionName, Supplier};

/// The problems of the root file against the extensions that exist: each
/// enabled extension is built in or local.
pub(crate) fn enabled_extensions(
    root: &RootFile,
    locals: &[ExtensionFile],
    builtins: &[ExtensionName],
) -> Vec<Problem> {
    let enabled = root.workspace.extensions.iter().flatten();
    enabled
        .filter(|name| !builtins.contains(name) && locals.iter().all(|local| local.name != **name))
        .map(|name| {
            Problem::new(
                root.workspace.line,
                ProblemKind::Invalid {
                    key: "workspace.extensions".to_owned(),
                    reason: format!("`{name}` is neither built in nor a file in .urepo/extensions"),
                },
            )
        })
        .collect()
}

/// The problems of a local extension whose file is named `stem`: its name
/// is its file's, and is neither a built-in name nor `explicit`.
pub(crate) fn extension_file(
    file: &ExtensionFile,
    stem: &str,
    builtins: &[ExtensionName],
) -> Vec<Problem> {
    let mut problems = Vec::new();
    let mut invalid = |reason: String| {
        problems.push(Problem::new(
            file.line,
            ProblemKind::Invalid {
                key: "extension.name".to_owned(),
                reason,
            },
        ));
    };
    if file.name.as_str() != stem {
        invalid(format!(
            "`{}` differs from the file's name, `{stem}`",
            file.name
        ));
    }
    if builtins.contains(&file.name) {
        invalid(format!(
            "`{}` is the name of a built-in extension",
            file.name
        ));
    }
    if file.name.as_str() == Supplier::EXPLICIT_ID {
        invalid(format!(
            "`{}` names the tasks of project files",
            Supplier::EXPLICIT_ID
        ));
    }
    problems
}

/// The problems of a release file against the root file: its environment
/// exists and takes release files.
pub(crate) fn release_file(root: &RootFile, file: &ReleaseFile) -> Vec<Problem> {
    let reason = match root.environment(&file.environment) {
        None => format!(
            "`{}` names no environment of the root file",
            file.environment
        ),
        Some(environment) if environment.auto == Some(true) => format!(
            "`{}` releases every passing commit, so it takes no release file",
            file.environment
        ),
        Some(_) => return Vec::new(),
    };
    vec![Problem::new(
        None,
        ProblemKind::Invalid {
            key: "commit".to_owned(),
            reason,
        },
    )]
}

/// The problems of a project file against the root file: each release table
/// names an environment, an `after` that precedes it, an enabled `use`
/// extension, and approvers when it needs approvals.
pub(crate) fn project_file(root: &RootFile, file: &ProjectFile) -> Vec<Problem> {
    let mut problems = Vec::new();
    let chain = root.chain();
    for table in &file.releases {
        let mut invalid = |key: &str, reason: String| {
            problems.push(Problem::new(
                table.line,
                ProblemKind::Invalid {
                    key: format!("release.{}.{key}", table.environment),
                    reason,
                },
            ));
        };
        let Some(position) = chain
            .iter()
            .position(|environment| environment.name == table.environment)
        else {
            let reason = format!(
                "`{}` names no environment of the root file",
                table.environment
            );
            problems.push(Problem::new(
                table.line,
                ProblemKind::Invalid {
                    key: format!("release.{}", table.environment),
                    reason,
                },
            ));
            continue;
        };
        if let Some(after) = table.gates.preceding()
            && !chain[..position]
                .iter()
                .any(|environment| environment.name == *after)
        {
            invalid(
                "after",
                format!(
                    "`{after}` is not an environment before `{}`",
                    table.environment
                ),
            );
        }
        if let Some(extension) = &table.extension
            && !root
                .workspace
                .extensions
                .iter()
                .flatten()
                .any(|enabled| enabled == extension)
        {
            invalid("use", format!("`{extension}` is not an enabled extension"));
        }
        let gates = table.gates.over(&chain[position].to_environment().gates);
        let sets_approvals = table.gates.approvals.is_some() || table.gates.approvers.is_some();
        if sets_approvals && gates.approvals > 0 && gates.approvers.is_empty() {
            invalid(
                "approvers",
                "approvals need approvers whose reviews count".to_owned(),
            );
        }
        if gates.soak.is_some() && gates.after.is_none() {
            invalid(
                "soak",
                "a release with no preceding environment has nothing to soak in".to_owned(),
            );
        }
    }
    problems
}
