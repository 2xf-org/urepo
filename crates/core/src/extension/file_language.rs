//! A language that the file gives, in `[lang.<name>]` with `detect`.

use urepo_api::path::join;
use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundProject, Language, TasksAnswer, TasksQuestion,
    Workspace,
};
use urepo_sys::{BoxFuture, Kind, Sys};

/// A language of the file: each folder that holds the file `detect` is a
/// project, alone in its workspace. Its tasks are the tasks of
/// `[lang.<name>.task]`, which the core adds to each project of the
/// language.
pub(crate) struct FileLanguage {
    /// The name of the table, such as `go`.
    pub(crate) name: String,
    /// The file that makes a folder a project, from the folder, such as
    /// `go.mod`.
    pub(crate) detect: String,
}

impl Language for FileLanguage {
    fn name(&self) -> &str {
        &self.name
    }

    fn find<'a>(
        &'a self,
        sys: &'a dyn Sys,
        question: &'a FindQuestion,
    ) -> BoxFuture<'a, Result<FindAnswer, ExtensionError>> {
        Box::pin(async move {
            let mut answer = FindAnswer::default();
            for folder in &question.folders {
                let detected = join(folder, &self.detect);
                let metadata = sys
                    .metadata(&question.root.join(&detected))
                    .map_err(|error| {
                        ExtensionError::new(format!(
                            "urepo cannot read {detected}: {error}\n  fix: make {detected} readable"
                        ))
                    })?;
                if !metadata.is_some_and(|metadata| metadata.kind == Kind::File) {
                    continue;
                }
                answer.workspaces.push(Workspace {
                    path: folder.clone(),
                    ..Workspace::default()
                });
                answer.projects.push(FoundProject {
                    path: folder.clone(),
                    workspace: folder.clone(),
                    needs: Vec::new(),
                    locked: None,
                    failure: None,
                });
                answer.read.push(detected);
            }
            Ok(answer)
        })
    }

    fn tasks<'a>(
        &'a self,
        _sys: &'a dyn Sys,
        _question: &'a TasksQuestion,
    ) -> BoxFuture<'a, Result<TasksAnswer, ExtensionError>> {
        Box::pin(async { Ok(TasksAnswer::default()) })
    }
}
