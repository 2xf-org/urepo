//! Rules that hold between files, checked once each file reads on its own.

use crate::config::files::extension_file::ExtensionFile;
use crate::config::files::project_file::ProjectFile;
use crate::config::files::root_file::RootFile;
use crate::config::problem::{Problem, ProblemKind};
use crate::config::tables::after_key::After;
use crate::model::{ExtensionName, Supplier};

/// The problems of the root file against the extensions that exist: each
/// skipped extension is built in or local.
pub(crate) fn skipped_extensions(
    root: &RootFile,
    locals: &[ExtensionFile],
    builtins: &[ExtensionName],
) -> Vec<Problem> {
    let skipped = root.workspace.skip.iter().flatten();
    skipped
        .filter(|name| !builtins.contains(name) && locals.iter().all(|local| local.name != **name))
        .map(|name| {
            Problem::new(
                root.workspace.line,
                ProblemKind::Invalid {
                    key: "workspace.skip".to_owned(),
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

/// The problems of a project file against the root file: each release table
/// names an environment and an `after` that precedes it. `[release]` names
/// no environment and has no `after`.
pub(crate) fn project_file(root: &RootFile, file: &ProjectFile) -> Vec<Problem> {
    let mut problems = Vec::new();
    let chain = root.chain();
    for table in &file.releases {
        let Some(environment) = &table.environment else {
            continue;
        };
        let mut invalid = |key: &str, reason: String| {
            problems.push(Problem::new(
                table.line,
                ProblemKind::Invalid {
                    key: format!("release.{environment}.{key}"),
                    reason,
                },
            ));
        };
        let Some(position) = chain
            .iter()
            .position(|candidate| candidate.name == *environment)
        else {
            let reason = format!("`{environment}` names no environment of the root file");
            problems.push(Problem::new(
                table.line,
                ProblemKind::Invalid {
                    key: format!("release.{environment}"),
                    reason,
                },
            ));
            continue;
        };
        if let Some(after) = table.after.as_ref().and_then(After::preceding)
            && !chain[..position]
                .iter()
                .any(|candidate| candidate.name == *after)
        {
            invalid(
                "after",
                format!("`{after}` is not an environment before `{environment}`"),
            );
        }
    }
    problems
}
