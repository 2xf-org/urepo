//! What the tests of every extension share: asking one question in a
//! simulated world.

use std::path::Path;
use urepo_core::extension::{
    DiscoverAnswer, DiscoverRequest, Extension, ExtensionError, InputsAnswer, InputsRequest,
    TasksAnswer, TasksRequest,
};

use urepo_core::model::TaskAddress;
use urepo_sys::Sys;
use urepo_sys::sim::World;

/// The workspace root of every simulated workspace.
pub(crate) const ROOT: &str = "/work";

/// A new world whose `PATH` is a folder that no real tool lives in.
pub(crate) fn world() -> World {
    let mut world = World::new(7);
    world.set_variable("PATH", "/usr/bin");
    world
}

pub(crate) fn discover(
    world: &mut World,
    extension: &dyn Extension,
) -> Result<Option<DiscoverAnswer>, ExtensionError> {
    world
        .run(async |sys| ask_discover(sys, extension).await)
        .finished()
        .expect("the run is not killed")
}

/// Whether a question is asked alone or after `discover`.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum After {
    /// Alone.
    Nothing,
    /// After `discover`.
    Discover,
}

/// The `tasks` answer for `project`, asked alone.
pub(crate) fn tasks(
    world: &mut World,
    extension: &dyn Extension,
    project: &str,
) -> Result<Option<TasksAnswer>, ExtensionError> {
    tasks_after(world, extension, project, After::Nothing)
}

/// The `inputs` answer for `task`, asked alone.
pub(crate) fn inputs(
    world: &mut World,
    extension: &dyn Extension,
    task: &str,
) -> Result<Option<InputsAnswer>, ExtensionError> {
    inputs_after(world, extension, task, After::Nothing)
}

/// Asks `extension` to discover the projects among the folders of the
/// workspace at [`ROOT`], as the graph does before any other question.
async fn ask_discover(
    sys: &dyn Sys,
    extension: &dyn Extension,
) -> Result<Option<DiscoverAnswer>, ExtensionError> {
    let folders = urepo_core::graph::folders(sys, Path::new(ROOT))
        .expect("the simulated workspace can be walked");
    extension.discover(sys, &DiscoverRequest { folders }).await
}

/// The `tasks` answer for `project`; with [`After::Discover`], asked after
/// `discover`, as the graph asks, for an extension that keeps what it found.
pub(crate) fn tasks_after(
    world: &mut World,
    extension: &dyn Extension,
    project: &str,
    after: After,
) -> Result<Option<TasksAnswer>, ExtensionError> {
    let request = TasksRequest {
        project: project.to_owned(),
        images: Vec::new(),
    };
    world
        .run(async |sys| {
            if after == After::Discover {
                ask_discover(sys, extension).await?;
            }
            extension.tasks(sys, &request).await
        })
        .finished()
        .expect("the run is not killed")
}

/// The `inputs` answer for `task`; with [`After::Discover`], asked after
/// `discover`.
pub(crate) fn inputs_after(
    world: &mut World,
    extension: &dyn Extension,
    task: &str,
    after: After,
) -> Result<Option<InputsAnswer>, ExtensionError> {
    let task: TaskAddress = task.parse().expect("the test names a task address");
    let request = InputsRequest {
        // Each test names its project after its folder.
        project: task.project.to_string(),
        task,
    };
    world
        .run(async |sys| {
            if after == After::Discover {
                ask_discover(sys, extension).await?;
            }
            extension.inputs(sys, &request).await
        })
        .finished()
        .expect("the run is not killed")
}

/// The commands of a `tasks` answer, by task name.
pub(crate) fn commands(answer: &TasksAnswer) -> Vec<(String, Vec<String>)> {
    answer
        .tasks
        .iter()
        .map(|(name, table)| (name.to_string(), table.run.clone()))
        .collect()
}
