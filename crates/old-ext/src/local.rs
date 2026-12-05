//! The local extension runner: reads `.urepo/extensions/<name>.toml` as an [`Extension`].

use std::path::{Path, PathBuf};

use urepo_old_core::config::ExtensionFile;
use urepo_old_core::extension::{
    DiscoverAnswer, DiscoverRequest, DiscoveredProject, Extension, ExtensionError, Question, Reply,
    TasksAnswer, TasksRequest,
};
use urepo_old_core::model::{ExtensionName, relative_path};
use urepo_sys::Sys;

use crate::asking::Asking;

/// An extension that a repository writes in `.urepo/extensions`.
///
/// It detects the folders that hold the file `[detect] file` names, and
/// supplies the `[task.N]` tables to every project it detects.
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
            extension: &self.file.name,
            question: Question::Discover,
            sys,
            root: &self.root,
        };
        let projects = request
            .folders
            .iter()
            .filter(|folder| asking.is_file(&relative_path::join(folder, &detect.file)))
            .map(|folder| DiscoveredProject {
                path: relative_path::shown(folder).to_owned(),
                depends: Vec::new(),
                after: Vec::new(),
            })
            .collect();
        Ok(Some(DiscoverAnswer { projects }))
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
        Box::pin(async move { self.detect(sys, request) })
    }

    fn tasks<'call>(
        &'call self,
        _sys: &'call dyn Sys,
        _request: &'call TasksRequest,
    ) -> Reply<'call, TasksAnswer> {
        let answer = (!self.file.tasks.is_empty()).then(|| TasksAnswer {
            tasks: self.file.tasks.clone(),
        });
        Box::pin(async move { Ok(answer) })
    }
}
