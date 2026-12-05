//! Why the projects cannot be found.

use thiserror::Error;
use urepo_api::ExtensionError;

/// Why the projects of a repository cannot be found.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ProjectError {
    /// A language extension did not answer.
    #[error("the language {lang} cannot find its projects: {source}")]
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
