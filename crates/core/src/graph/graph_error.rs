//! Why the graph of a workspace cannot be resolved, or a target names
//! nothing in it.

use std::path::PathBuf;

use thiserror::Error;

use crate::error::{ExitStatus, Fault};
use crate::ignore::IgnoreFileError;
use crate::model::{
    ContractName, ExtensionName, ImageName, NameError, ProjectName, ReleaseAddress, TaskAddress,
    TaskName, TaskReference,
};

/// Why the graph cannot be resolved, or why a target selects nothing.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum GraphError {
    /// A file or a folder exists and cannot be read.
    #[error("{source}")]
    Read {
        /// The file or folder.
        path: PathBuf,
        /// What the world reported.
        source: urepo_sys::Error,
    },
    /// A project's folder gives no valid name, and its file sets none.
    #[error("the project in `{folder}` needs a name: {source}; set `[project] name`")]
    FolderName {
        /// The folder, relative to the workspace root.
        folder: String,
        /// Why the name derived from the folder is refused.
        source: NameError,
    },
    /// Two projects have one name.
    #[error("the projects in `{first}` and `{second}` are both named `{name}`")]
    DuplicateProject {
        /// The name.
        name: ProjectName,
        /// The folder of one project.
        first: String,
        /// The folder of the other.
        second: String,
    },
    /// `depends` or `requires` names no project.
    #[error("`{project}` names `{name}` in `{key}`, but no project has that name")]
    UnknownProject {
        /// The project whose file names it.
        project: ProjectName,
        /// `project.depends` or `project.requires`.
        key: &'static str,
        /// The name that matches no project.
        name: ProjectName,
    },
    /// An extension reports an edge to a folder that holds no project.
    #[error(
        "the extension `{extension}` reports that `{project}` depends on `{folder}`, but that folder holds no project"
    )]
    UnknownEdge {
        /// The extension that reported the edge.
        extension: ExtensionName,
        /// The project that depends.
        project: ProjectName,
        /// The folder it depends on, relative to the workspace root.
        folder: String,
    },
    /// A project file's `[task.N]` without `run`, where no enabled extension
    /// infers a task of that name to extend.
    #[error(
        "`{project}` states [task.{task}] without `run`, and no enabled extension infers a `{task}` task for it to extend; add `run`"
    )]
    NothingToExtend {
        /// The project.
        project: ProjectName,
        /// The task.
        task: TaskName,
    },
    /// A project file without a `[project]` table in a folder no extension
    /// detects, so nothing would read it.
    #[error(
        "`{}` has no [project] table, and no enabled extension detects its folder",
        path.display()
    )]
    StrayProjectFile {
        /// The file, relative to the workspace root.
        path: PathBuf,
    },
    /// Projects depend on each other in a cycle.
    #[error("projects depend on each other in a cycle: {}", join(cycle))]
    ProjectCycle {
        /// The cycle, which ends with the project it starts with.
        cycle: Vec<ProjectName>,
    },
    /// Tasks wait for each other in a cycle.
    #[error("tasks wait for each other in a cycle: {}", join(cycle))]
    TaskCycle {
        /// The cycle, which ends with the task it starts with.
        cycle: Vec<TaskAddress>,
    },
    /// A task reference names a task that does not exist.
    #[error("`{referrer}` names `{reference}` in `{key}`, but there is no such task")]
    UnknownTask {
        /// The task, or the project of the release table, whose key names it.
        referrer: String,
        /// The key: `after`, or `release.N.prepare`, `release.N.before` or
        /// `release.N.finally`.
        key: String,
        /// The reference as written.
        reference: TaskReference,
    },
    /// Two extensions infer one task name for a project, and its file does
    /// not define the task.
    #[error(
        "`{first}` and `{second}` both infer the task `{task}` of `{project}`; define [task.{task}] in its project file, or name one of them in `[workspace] skip`"
    )]
    SameTask {
        /// The project.
        project: ProjectName,
        /// The task's name.
        task: TaskName,
        /// The extension that inferred it first.
        first: ExtensionName,
        /// The other.
        second: ExtensionName,
    },
    /// Two projects declare one image name.
    #[error("`{first}` and `{second}` both declare the image `{image}`; image names are unique")]
    DuplicateImage {
        /// The image's name.
        image: ImageName,
        /// One project that declares it.
        first: ProjectName,
        /// The other.
        second: ProjectName,
    },
    /// A task names an image in `images` that no project declares.
    #[error("`{task}` names `{image}` in `images`, but no project declares [image.{image}]")]
    UnknownImage {
        /// The task.
        task: TaskAddress,
        /// The image as named.
        image: ImageName,
    },
    /// A task names a declared image, and no task builds it.
    #[error(
        "a task names the image `{image}` in `images`, but there is no task `{builder}` to build it; enable the docker extension"
    )]
    NoImageTask {
        /// The image.
        image: ImageName,
        /// The task that would build it.
        builder: TaskAddress,
    },
    /// A target is neither a project name nor a task address.
    #[error("the target is not valid: {source}")]
    Target {
        /// Why it was refused.
        source: NameError,
    },
    /// A target names no project.
    #[error("no project is named `{target}` or lies below it")]
    NoProject {
        /// The target as given.
        target: String,
    },
    /// No selected project has the task.
    #[error("no project in `{target}` has a task named `{task}`")]
    NoTask {
        /// The task's name.
        task: TaskName,
        /// The project the selection started from, or `.` for the root.
        target: String,
    },
    /// A task address names a task that does not exist.
    #[error("there is no task `{address}`")]
    UnknownAddress {
        /// The address as given.
        address: TaskAddress,
    },
    /// No project owns the folder the command acts in: the workspace root
    /// is not a project, and the folder is not inside one.
    #[error("no project owns {}", folder.display())]
    NoOwner {
        /// The folder.
        folder: PathBuf,
    },
    /// The folder the command acts in is outside the workspace.
    #[error("{} is outside the workspace in {}", folder.display(), workspace.display())]
    OutsideWorkspace {
        /// The folder.
        folder: PathBuf,
        /// The workspace root.
        workspace: PathBuf,
    },
    /// A release address names a project without a release table for its
    /// environment.
    #[error("`{}` has no [release.{}] table", address.project, address.environment)]
    NoRelease {
        /// The address as given.
        address: ReleaseAddress,
    },
    /// A contract's `check` task does not pass `UREPO_PEER_COMMIT`, so its key
    /// cannot tell one peer commit from another.
    #[error(
        "the check {task} of contract `{contract}` does not name UREPO_PEER_COMMIT in `pass`, so its record cannot say which peer commit it checked"
    )]
    CheckWithoutPeer {
        /// The contract.
        contract: ContractName,
        /// Its check task.
        task: TaskAddress,
    },
}

impl Fault for GraphError {
    fn exit_status(&self) -> ExitStatus {
        match self {
            Self::Read { .. } => ExitStatus::Failed,
            Self::FolderName { .. }
            | Self::DuplicateProject { .. }
            | Self::UnknownProject { .. }
            | Self::UnknownEdge { .. }
            | Self::NothingToExtend { .. }
            | Self::StrayProjectFile { .. }
            | Self::ProjectCycle { .. }
            | Self::TaskCycle { .. }
            | Self::UnknownTask { .. }
            | Self::SameTask { .. }
            | Self::DuplicateImage { .. }
            | Self::UnknownImage { .. }
            | Self::NoImageTask { .. }
            | Self::Target { .. }
            | Self::NoProject { .. }
            | Self::NoTask { .. }
            | Self::UnknownAddress { .. }
            | Self::NoOwner { .. }
            | Self::OutsideWorkspace { .. }
            | Self::NoRelease { .. }
            | Self::CheckWithoutPeer { .. } => ExitStatus::Invalid,
        }
    }
}

impl From<IgnoreFileError> for GraphError {
    fn from(error: IgnoreFileError) -> Self {
        Self::Read {
            path: error.path,
            source: error.source,
        }
    }
}

/// Writes a cycle as `a -> b -> a`.
fn join<T: ToString>(cycle: &[T]) -> String {
    let names: Vec<String> = cycle.iter().map(ToString::to_string).collect();
    names.join(" -> ")
}
