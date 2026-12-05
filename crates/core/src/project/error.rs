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
    /// The file names a project that urepo did not find.
    #[error(
        "urepo.toml names the project {name} in {key}, and no folder holds it{close}\n  fix: {fix}"
    )]
    Unknown {
        /// The name as the file writes it.
        name: String,
        /// The key that names it, such as `project.a.needs`.
        key: String,
        /// The names of projects that are spelled like it, as a sentence that
        /// starts with `. `, or nothing.
        close: String,
        /// What corrects it.
        fix: String,
    },
    /// `[check]` names a task that no project has.
    #[error(
        "[check] names the task {task}, and no project has it\n  fix: remove \"{task}\" from tasks in [check] of urepo.toml"
    )]
    NoCheckTask {
        /// The name of the task.
        task: String,
    },
    /// A task of the file has no command.
    #[error("{key} has no command\n  fix: add run = \"<command>\" to [{key}] in urepo.toml")]
    NoCommand {
        /// The key of the task, such as `project.a.task.migrate`.
        key: String,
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
