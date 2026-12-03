//! The local extension runner: executes `.urepo/extensions/<name>.toml` as an [`Extension`].

use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use urepo_core::config::ExtensionFile;
use urepo_core::extension::{
    ApplyAnswer, ApplyRequest, CurrentAnswer, CurrentRequest, DiscoverAnswer, DiscoverRequest,
    DiscoveredProject, Extension, ExtensionError, InputsAnswer, InputsRequest, InstancesAnswer,
    InstancesRequest, MessageVersion, PlanAnswer, PlanRequest, Question, Reply, Request,
    TasksAnswer, TasksRequest,
};
use urepo_core::model::{ExtensionName, relative_path};
use urepo_sys::{Command, Input, Sys, Variables};

use crate::asking::{self, Asking};

/// An extension that a repository writes in `.urepo/extensions`.
///
/// It detects the folders that hold the file `[detect] file` names, supplies
/// the `[task.N]` tables to every project it detects, and answers each
/// question for which `[commands]` names a command. The command runs via
/// `sh -c` in the workspace root, or for `current`, `plan` and `apply` in the
/// `root` of the request, the checkout the release runs in; it reads the JSON
/// request on standard input, and prints the JSON answer on standard output.
///
/// A command for `discover` replaces the detection, and a command for `tasks`
/// adds to the tables, replacing a table of the same name.
pub struct Local {
    file: ExtensionFile,
    root: PathBuf,
}

impl Local {
    /// The extension that `file` describes, in the workspace at `root`.
    #[must_use]
    pub fn new(file: ExtensionFile, root: &Path) -> Self {
        Self {
            file,
            root: root.to_path_buf(),
        }
    }

    fn asking<'call>(&'call self, sys: &'call dyn Sys, question: Question) -> Asking<'call> {
        Asking {
            extension: &self.file.name,
            question,
            sys,
            root: &self.root,
        }
    }

    /// The answer of `command` to `request`, or `None` when the file names no
    /// command for the question. The command sees `variables`.
    async fn ask<T: DeserializeOwned>(
        &self,
        sys: &dyn Sys,
        command: Option<&str>,
        request: Request,
        variables: fn(&dyn Sys) -> Variables,
    ) -> Result<Option<T>, ExtensionError> {
        let Some(command) = command else {
            return Ok(None);
        };
        let question = request.question();
        let asking = self.asking(sys, question);
        let folder = match &request {
            Request::Current(release) => PathBuf::from(&release.root),
            Request::Plan(release) => PathBuf::from(&release.root),
            Request::Apply(release) => PathBuf::from(&release.root),
            _ => self.root.clone(),
        };
        let document = serde_json::to_vec(&request)
            .expect("a request is a JSON document, which always serializes");
        let command_line = Command {
            variables: variables(sys).into(),
            input: Input::Bytes(document),
            ..Command::shell(command, folder)
        };
        let finished = asking.run(command_line).await?;
        if let Some(failure) = finished.failure {
            // `sh` answers 126 for a program it may not execute and 127 for
            // one it cannot find, before the command ran at all.
            if matches!(finished.status, Some(126 | 127)) {
                return Err(ExtensionError::Unstartable {
                    extension: self.file.name.clone(),
                    question,
                    command: command.to_owned(),
                    reason: failure,
                });
            }
            return Err(asking.failed(failure));
        }
        serde_json::from_slice(&finished.stdout)
            .map(Some)
            .map_err(|error| asking.malformed(error))
    }

    /// The projects at the folders that hold the detection file.
    fn detect(
        &self,
        sys: &dyn Sys,
        request: &DiscoverRequest,
    ) -> Result<Option<DiscoverAnswer>, ExtensionError> {
        let Some(detect) = &self.file.detect else {
            return Ok(None);
        };
        let asking = Asking {
            root: Path::new(&request.root),
            ..self.asking(sys, Question::Discover)
        };
        let tree = asking.walk_folders()?;
        let mut read = tree.ignore_files;
        let mut projects = Vec::new();
        for folder in tree.folders {
            let file = relative_path::join(&folder, &detect.file);
            if asking.is_file(&file) {
                read.push(file);
                projects.push(DiscoveredProject {
                    path: relative_path::shown(&folder).to_owned(),
                    depends: Vec::new(),
                    after: Vec::new(),
                });
            }
        }
        Ok(Some(DiscoverAnswer {
            v: MessageVersion,
            read,
            projects,
        }))
    }
}

impl Extension for Local {
    fn name(&self) -> &ExtensionName {
        &self.file.name
    }

    fn schema(&self) -> u32 {
        self.file.schema
    }

    fn discover<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call DiscoverRequest,
    ) -> Reply<'call, DiscoverAnswer> {
        Box::pin(async move {
            match &self.file.commands.discover {
                Some(command) => {
                    self.ask(
                        sys,
                        Some(command),
                        Request::Discover(request.clone()),
                        asking::recorded,
                    )
                    .await
                }
                None => self.detect(sys, request),
            }
        })
    }

    fn tasks<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        Box::pin(async move {
            let command = self.file.commands.tasks.as_deref();
            let asked: Option<TasksAnswer> = self
                .ask(
                    sys,
                    command,
                    Request::Tasks(request.clone()),
                    asking::recorded,
                )
                .await?;
            if asked.is_none() && self.file.tasks.is_empty() {
                return Ok(None);
            }
            let mut tasks = self.file.tasks.clone();
            tasks.extend(asked.into_iter().flat_map(|answer| answer.tasks));
            Ok(Some(TasksAnswer {
                v: MessageVersion,
                tasks,
            }))
        })
    }

    fn inputs<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call InputsRequest,
    ) -> Reply<'call, InputsAnswer> {
        let command = self.file.commands.inputs.as_deref();
        Box::pin(self.ask(
            sys,
            command,
            Request::Inputs(request.clone()),
            asking::recorded,
        ))
    }

    fn instances<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call InstancesRequest,
    ) -> Reply<'call, InstancesAnswer> {
        let command = self.file.commands.instances.as_deref();
        Box::pin(self.ask(
            sys,
            command,
            Request::Instances(request.clone()),
            Variables::all,
        ))
    }

    fn current<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call CurrentRequest,
    ) -> Reply<'call, CurrentAnswer> {
        let command = self.file.commands.current.as_deref();
        Box::pin(self.ask(
            sys,
            command,
            Request::Current(request.clone()),
            Variables::all,
        ))
    }

    fn plan<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call PlanRequest,
    ) -> Reply<'call, PlanAnswer> {
        let command = self.file.commands.plan.as_deref();
        Box::pin(self.ask(sys, command, Request::Plan(request.clone()), Variables::all))
    }

    fn apply<'call>(
        &'call self,
        sys: &'call dyn Sys,
        request: &'call ApplyRequest,
    ) -> Reply<'call, ApplyAnswer> {
        let command = self.file.commands.apply.as_deref();
        Box::pin(self.ask(
            sys,
            command,
            Request::Apply(request.clone()),
            Variables::all,
        ))
    }
}
