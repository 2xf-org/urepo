//! What the tests of every extension share: asking one question in a
//! simulated world.

use urepo_core::extension::{
    DiscoverAnswer, DiscoverRequest, Extension, ExtensionError, InputsAnswer, InputsRequest,
    MessageVersion, TasksAnswer, TasksRequest,
};
use urepo_core::model::TaskAddress;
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
    let request = DiscoverRequest {
        v: MessageVersion,
        root: ROOT.to_owned(),
    };
    world
        .run(async |sys| extension.discover(sys, &request).await)
        .finished()
        .expect("the run is not killed")
}

pub(crate) fn tasks(
    world: &mut World,
    extension: &dyn Extension,
    project: &str,
) -> Result<Option<TasksAnswer>, ExtensionError> {
    let request = TasksRequest {
        v: MessageVersion,
        project: project.to_owned(),
    };
    world
        .run(async |sys| extension.tasks(sys, &request).await)
        .finished()
        .expect("the run is not killed")
}

pub(crate) fn inputs(
    world: &mut World,
    extension: &dyn Extension,
    task: &str,
) -> Result<Option<InputsAnswer>, ExtensionError> {
    let task: TaskAddress = task.parse().expect("the test names a task address");
    let request = InputsRequest {
        v: MessageVersion,
        // Each test names its project after its folder.
        project: task.project.to_string(),
        task,
    };
    world
        .run(async |sys| extension.inputs(sys, &request).await)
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
