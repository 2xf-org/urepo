//! Why the projects cannot be found.

use thiserror::Error;
use urepo_api::ExtensionError;

/// Why the projects of a repository cannot be found.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ProjectError {
    /// A language extension did not answer.
    #[error(
        "the language {lang} cannot find its projects: {source}{}",
        if source.to_string().contains("\n  fix: ") { "" } else { "\n  fix: correct the manifest that it names, and run the command again" }
    )]
    Language {
        /// The name of the language.
        lang: String,
        /// What it reported.
        source: ExtensionError,
    },
    /// Two languages found a project in one folder.
    #[error(
        "{path} is a project of both {first} and {second}\n  fix: add lang = \"{first}\" or lang = \"{second}\" to [project.{name}] in urepo.toml"
    )]
    TwoLanguages {
        /// The name of the project.
        name: String,
        /// The folder, from the root of the repository.
        path: String,
        /// The name of one language.
        first: String,
        /// The name of the other language.
        second: String,
    },
    /// The file breaks a rule about the projects, at a line or not.
    #[error(
        "{}{message}\n  fix: {fix}",
        line.map_or_else(String::new, |line| format!("urepo.toml:{line}: "))
    )]
    File {
        /// The line of `urepo.toml`, or `None` when the problem has no line
        /// in it.
        line: Option<usize>,
        /// What is wrong.
        message: String,
        /// What corrects it.
        fix: String,
    },
    /// A folder project has the name of the repository, which the project
    /// at the root takes.
    #[error(
        "the root of the repository and the folder {path} are both projects named {name}\n  fix: change name in urepo.toml, or rename the folder {path}"
    )]
    RootName {
        /// The name of the repository.
        name: String,
        /// The folder of the other project.
        path: String,
    },
    /// An output of a task holds the folder of another project, or lies in
    /// it.
    #[error("{message}")]
    Output {
        /// What is wrong, with the fix.
        message: String,
    },
    /// Two tasks of one project write one output, or one inside the other.
    #[error(
        "{project}:{first} writes {first_output} and {project}:{second} writes {second_output}, so one holds the other\n  fix: give {project}:{first} and {project}:{second} outputs that do not hold each other, in [project.{project}.task] of urepo.toml"
    )]
    SharedOutput {
        /// The name of the project.
        project: String,
        /// The task that comes first.
        first: String,
        /// Its output.
        first_output: String,
        /// The other task.
        second: String,
        /// Its output.
        second_output: String,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_language_that_gives_no_fix_gets_one() {
        let failed = |message: &str| ProjectError::Language {
            lang: "python".to_owned(),
            source: ExtensionError::new(message),
        };
        assert_eq!(
            failed("cannot read a/pyproject.toml: Permission denied").to_string(),
            "the language python cannot find its projects: cannot read a/pyproject.toml: Permission denied\n  fix: correct the manifest that it names, and run the command again"
        );
        assert_eq!(
            failed("a/pyproject.toml is not TOML\n  fix: correct a/pyproject.toml").to_string(),
            "the language python cannot find its projects: a/pyproject.toml is not TOML\n  fix: correct a/pyproject.toml"
        );
    }
}
