//! Why the projects cannot be found.

use thiserror::Error;

/// Why the projects of a repository cannot be found.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum ProjectError {
    /// A language extension did not answer.
    #[error("the language {lang} cannot find its projects: {message}")]
    Language {
        /// The language.
        lang: String,
        /// What it reported.
        message: String,
    },
    /// Two folders hold projects with one name.
    #[error(
        "two projects have the name {name}: {first} and {second}\n  fix: give one of them another name in its manifest"
    )]
    Duplicate {
        /// The name.
        name: String,
        /// The folder of the first.
        first: String,
        /// The folder of the second.
        second: String,
    },
    /// Two languages found a project in one folder.
    #[error(
        "{name} in {path} is a project of both {first} and {second}\n  fix: add lang = \"{first}\" or lang = \"{second}\" to [project.{name}] in urepo.toml"
    )]
    TwoLanguages {
        /// The name.
        name: String,
        /// The folder.
        path: String,
        /// One language.
        first: String,
        /// The other language.
        second: String,
    },
    /// The file names a project that urepo did not find.
    #[error("urepo.toml names the project {name} in {key}, and no folder holds it\n  fix: {fix}")]
    Unknown {
        /// The name.
        name: String,
        /// The key that names it, such as `project.a.needs`.
        key: String,
        /// What corrects it.
        fix: String,
    },
    /// A task of the file has no command.
    #[error("{key} has no command\n  fix: add run = \"<command>\" to [{key}] in urepo.toml")]
    NoCommand {
        /// The key of the task, such as `project.a.task.migrate`.
        key: String,
    },
    /// The repository sets something that this urepo does not run.
    #[error(
        "{what} is not built yet in this urepo\n  fix: remove {what}, or use a urepo that runs it"
    )]
    Unsupported {
        /// What the repository sets, such as `lang.go.detect`.
        what: String,
    },
}
