//! Why local services did not start, stop, or get their ports.

use urepo_api::ExtensionError;

/// An error of local services.
#[derive(Debug, thiserror::Error)]
pub enum ServiceError {
    /// The command names a project that is not there.
    #[error("{name} is not a project\n  fix: urepo list")]
    NotAProject {
        /// The name that the command gave.
        name: String,
    },
    /// The project, and the projects that it runs with, have no services.
    #[error(
        "{name} has no local services\n  fix: add compose to [project.{name}.services] in urepo.toml"
    )]
    NoServices {
        /// The project.
        name: String,
    },
    /// No project below the folder of the command has services.
    #[error(
        "no project below this folder has local services\n  fix: add [project.<name>.services] with compose to urepo.toml"
    )]
    NoneBelow,
    /// `with` names a project that is not there.
    #[error(
        "{project} runs with {with}, which is not a project\n  fix: remove \"{with}\" from with in [project.{project}.services]"
    )]
    WithUnknown {
        /// The project whose `with` names it.
        project: String,
        /// The name in `with`.
        with: String,
    },
    /// The names of `ports` are more than a block of ports holds.
    #[error(
        "the projects name {count} ports, and a worktree has {limit}\n  fix: remove names from ports in [project.<name>.services]"
    )]
    TooManyPorts {
        /// How many names there are.
        count: usize,
        /// How many ports a block holds.
        limit: usize,
    },
    /// Two names of `ports` give one variable.
    #[error(
        "{first} and {second} both give the variable {variable}\n  fix: rename one of them in ports of [project.<name>.services]"
    )]
    SameVariable {
        /// The variable.
        variable: String,
        /// The first name, with its project.
        first: String,
        /// The second name, with its project.
        second: String,
    },
    /// Every block of ports belongs to another worktree.
    #[error(
        "each block of ports belongs to another worktree\n  fix: remove the git worktrees that you do not use, with git worktree remove"
    )]
    Full,
    /// The machine refused a call.
    #[error(
        "{0}\n  fix: check that urepo can write ~/.urepo/ports and read the folder of the worktree"
    )]
    Machine(#[from] urepo_sys::Error),
    /// The services extension failed.
    #[error("{0}")]
    Extension(#[from] ExtensionError),
}
