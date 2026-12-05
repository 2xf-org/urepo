//! The one fake of `Extension`: canned answers to the questions it is
//! given, `None` to the rest, and a count of the questions it was asked.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use std::path::Path;
use urepo_old_core::config::TaskTable;
use urepo_old_core::extension::{
    ApplyAnswer, ApplyRequest, DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension,
    InputsAnswer, InputsRequest, Reply, TasksAnswer, TasksRequest,
};
use urepo_old_core::model::{ExtensionName, TaskName};

use urepo_sys::{Kind, Sys};

use super::world::ROOT;

/// The answer to `inputs`, for the one project the request must name.
#[derive(Clone)]
struct Inputs {
    project: String,
    files: Vec<String>,
    values: BTreeMap<String, String>,
}

/// An extension with canned answers. A question with no answer replies
/// `None`, as the trait's default does.
#[derive(Clone)]
pub(crate) struct FakeExtension {
    name: ExtensionName,
    schema: u32,
    projects: Option<Vec<DiscoveredProject>>,
    detects: Option<String>,
    tasks: Option<BTreeMap<TaskName, TaskTable>>,
    inputs: Option<Inputs>,
    /// When it answers `apply`: the value of the variable it notes.
    deploys: Option<Deployer>,
    asked: Arc<AtomicUsize>,
}

/// What an extension that answers `apply` notes: the value of `variable` in
/// each release it applies.
#[derive(Clone)]
struct Deployer {
    variable: String,
    seen: Arc<Mutex<Vec<Option<String>>>>,
}

impl FakeExtension {
    /// An extension named `name`, of key schema 1, that answers nothing.
    pub(crate) fn new(name: &str) -> Self {
        Self {
            name: name.parse().expect("the fixture names a valid extension"),
            schema: 1,
            projects: None,
            detects: None,
            tasks: None,
            inputs: None,
            deploys: None,
            asked: Arc::default(),
        }
    }

    /// The version of its key schema.
    pub(crate) fn schema(mut self, schema: u32) -> Self {
        self.schema = schema;
        self
    }

    /// Answers `discover` with a project in each of `folders`, depending on
    /// nothing.
    pub(crate) fn discovers(mut self, folders: &[&str]) -> Self {
        let projects = folders
            .iter()
            .map(|path| DiscoveredProject {
                path: (*path).to_owned(),
                depends: Vec::new(),
                after: Vec::new(),
            })
            .collect();
        self.projects = Some(projects);
        self
    }

    /// Answers `discover` with a project in each folder of the request that
    /// holds a file named `file`, as a local extension's `[detect]` does.
    pub(crate) fn detects(mut self, file: &str) -> Self {
        self.detects = Some(file.to_owned());
        self
    }

    /// Answers `tasks` with the task `name`, which runs `run`, for every
    /// project.
    pub(crate) fn supplies(mut self, name: &str, run: &str) -> Self {
        let table = TaskTable {
            run: vec![run.to_owned()],
            ..TaskTable::default()
        };
        let name = name.parse().expect("the fixture names a valid task");
        self.tasks
            .get_or_insert_with(BTreeMap::new)
            .insert(name, table);
        self
    }

    /// Answers `inputs` with `files` and `values`, and asserts that the
    /// request names `project`, the folder the project was found in.
    pub(crate) fn adds_inputs(
        mut self,
        project: &str,
        files: &[&str],
        values: &[(&str, &str)],
    ) -> Self {
        self.inputs = Some(Inputs {
            project: project.to_owned(),
            files: files.iter().map(|file| (*file).to_owned()).collect(),
            values: values
                .iter()
                .map(|(name, value)| ((*name).to_owned(), (*value).to_owned()))
                .collect(),
        });
        self
    }

    /// Answers `apply` with success, noting in `seen` the value of
    /// `variable` that each request sees.
    pub(crate) fn deploys(
        mut self,
        variable: &str,
        seen: &Arc<Mutex<Vec<Option<String>>>>,
    ) -> Self {
        self.deploys = Some(Deployer {
            variable: variable.to_owned(),
            seen: Arc::clone(seen),
        });
        self
    }

    /// Counts every question it is asked in `asked`, which outlives it.
    pub(crate) fn counted(mut self, asked: &Arc<AtomicUsize>) -> Self {
        self.asked = Arc::clone(asked);
        self
    }

    /// The extension, boxed as a registry takes it.
    pub(crate) fn boxed(self) -> Box<dyn Extension> {
        Box::new(self)
    }

    fn ask(&self) {
        self.asked.fetch_add(1, Ordering::SeqCst);
    }
}

impl Extension for FakeExtension {
    fn name(&self) -> &ExtensionName {
        &self.name
    }

    fn schema(&self) -> u32 {
        self.schema
    }

    fn discover<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call DiscoverRequest,
    ) -> Reply<'call, DiscoverAnswer> {
        self.ask();
        let detected = self.detects.as_ref().map(|file| {
            request
                .folders
                .iter()
                .filter(|folder| {
                    let path = Path::new(ROOT).join(folder.as_str()).join(file);
                    matches!(sys.metadata(&path), Ok(Some(found)) if found.kind == Kind::File)
                })
                .map(|folder| DiscoveredProject {
                    path: if folder.is_empty() {
                        ".".to_owned()
                    } else {
                        folder.clone()
                    },
                    depends: Vec::new(),
                    after: Vec::new(),
                })
                .collect()
        });
        let answer = self
            .projects
            .clone()
            .or(detected)
            .map(|projects| DiscoverAnswer { projects });
        Box::pin(async move { Ok(answer) })
    }

    fn tasks<'call>(
        &'call self,
        _: &'call dyn Sys,
        _: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        self.ask();
        let answer = self.tasks.clone().map(|tasks| TasksAnswer { tasks });
        Box::pin(async move { Ok(answer) })
    }

    fn inputs<'call>(
        &'call self,
        _: &'call dyn Sys,
        request: &'call InputsRequest,
    ) -> Reply<'call, InputsAnswer> {
        self.ask();
        let answer = self.inputs.clone().map(|inputs| {
            assert_eq!(
                request.project, inputs.project,
                "the request names the folder the project was found in"
            );
            InputsAnswer {
                files: inputs.files,
                values: inputs.values,
                present: Vec::new(),
            }
        });
        Box::pin(async move { Ok(answer) })
    }

    fn apply<'call>(
        &'call self,
        sys: &'call dyn Sys,
        _: &'call ApplyRequest,
    ) -> Reply<'call, ApplyAnswer> {
        self.ask();
        let answer = self.deploys.as_ref().map(|deployer| {
            deployer
                .seen
                .lock()
                .expect("no test panicked holding it")
                .push(sys.variable(&deployer.variable));
            ApplyAnswer {
                ok: true,
                output: String::new(),
            }
        });
        Box::pin(async move { Ok(answer) })
    }
}
