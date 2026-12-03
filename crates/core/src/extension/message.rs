//! The questions urepo asks an extension, and their answers. Paths are
//! relative to the workspace root and written with `/`.

use std::collections::BTreeMap;
use std::fmt::{self, Display};

use serde::Serialize;

use crate::config::TaskTable;
use crate::model::{
    Commit, EnvironmentName, Image, ImageName, InstanceName, ProjectName, TaskAddress, TaskName,
};

/// One of the five questions urepo asks an extension.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Question {
    /// Projects and the edges between them.
    Discover,
    /// The tasks of one project.
    Tasks,
    /// Extra files and values for the key of one task.
    Inputs,
    /// The steps a release would take, for display.
    Plan,
    /// Carries out the release of one instance.
    Apply,
}

impl Question {
    /// The question's name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Discover => "discover",
            Self::Tasks => "tasks",
            Self::Inputs => "inputs",
            Self::Plan => "plan",
            Self::Apply => "apply",
        }
    }
}

impl Display for Question {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// `discover`: which of the workspace's folders are projects.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoverRequest {
    /// Every folder of the workspace that urepo's one walk entered, relative
    /// to the root and written with `/`, the root as the empty string. The
    /// walk skips what git ignores, hidden folders, `node_modules`, and
    /// nested workspaces.
    pub folders: Vec<String>,
}

/// The answer to `discover`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DiscoverAnswer {
    /// The projects found.
    pub projects: Vec<DiscoveredProject>,
}

/// One project of a `discover` answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiscoveredProject {
    /// The project's folder.
    pub path: String,
    /// The folders of the projects it depends on, from its manifest.
    pub depends: Vec<String>,
    /// Tasks of other projects, named by folder, that every task this
    /// extension supplies for this project waits for.
    pub after: Vec<ProjectTask>,
}

/// A task of another project named by folder, before the graph maps folders
/// to project names.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProjectTask {
    /// The project's folder, relative to the workspace root.
    pub project: String,
    /// The task's name in that project.
    pub task: TaskName,
}

/// `tasks`: the tasks of one project.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TasksRequest {
    /// The project's folder, as `discover` reported it.
    pub project: String,
    /// The `[image.N]` tables of the project's file, with their defaults.
    pub images: Vec<Image>,
}

/// The answer to `tasks`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TasksAnswer {
    /// The tasks, each with the keys of `[task.N]`.
    pub tasks: BTreeMap<TaskName, TaskTable>,
}

/// `inputs`: extra inputs of one task's key.
///
/// The request carries `project`, the project's workspace-relative folder,
/// because `roots` or `[project] name` can cause the project name to differ
/// from the folder containing its manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputsRequest {
    /// The task.
    pub task: TaskAddress,
    /// The folder of the task's project, as `discover` reported it.
    pub project: String,
}

/// The answer to `inputs`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InputsAnswer {
    /// Files whose contents join the key. A folder adds every file of its
    /// tree.
    pub files: Vec<String>,
    /// Values that join the key, by name.
    pub values: BTreeMap<String, String>,
    /// Paths relative to the workspace root that must exist on disk for a
    /// store record to satisfy this task.
    pub present: Vec<String>,
}

/// `plan`: the steps a release from one commit to another would take.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanRequest {
    /// The project.
    pub project: ProjectName,
    /// The workspace root of the checkout the release runs in, as an absolute
    /// path: the target commit's tree.
    pub root: String,
    /// The project's folder, relative to `root`, `.` for the root.
    pub path: String,
    /// The environment.
    pub environment: EnvironmentName,
    /// The instance, `None` for the unnamed one.
    pub instance: Option<InstanceName>,
    /// The live commit, or `None` when nothing is live.
    pub from: Option<Commit>,
    /// The target commit.
    pub to: Commit,
}

/// The answer to `plan`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanAnswer {
    /// The steps, in order.
    pub steps: Vec<Step>,
}

/// One step of a plan, for display.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Step {
    /// What the step acts on, such as `Hub Backend`.
    pub on: String,
    /// What it does, such as `change` or `run`.
    #[serde(rename = "do")]
    pub action: String,
    /// What it changes or runs, such as `image`.
    pub what: String,
    /// How it is undone, such as `previous image`, or `none`.
    pub undo: String,
}

/// `apply`: release one instance.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyRequest {
    /// The project.
    pub project: ProjectName,
    /// The workspace root of the checkout the release runs in, as an absolute
    /// path: the target commit's tree.
    pub root: String,
    /// The project's folder, relative to `root`, `.` for the root.
    pub path: String,
    /// The environment.
    pub environment: EnvironmentName,
    /// The instance, `None` for the unnamed one.
    pub instance: Option<InstanceName>,
    /// The commit to release.
    pub commit: Commit,
    /// The digest of each image recorded under `trusted` for the commit.
    pub images: BTreeMap<ImageName, String>,
}

/// The answer to `apply`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ApplyAnswer {
    /// Whether the instance was released.
    pub ok: bool,
}
