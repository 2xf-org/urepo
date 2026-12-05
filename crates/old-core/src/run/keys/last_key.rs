//! The key document a task had when it last ran or was current on this
//! machine, kept under `.urepo/local/keys/` for `urepo task why`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use urepo_sys::Sys;

use crate::key::{InputFile, Key};
use crate::machine_state;
use crate::model::TaskAddress;
use crate::run::keys::keying::TaskDocument;

/// What `urepo task why` compares a task's key document with: the document of
/// its last run or hit on this machine, with the input files and extension
/// values it hashed.
///
/// It lives in `.urepo/local/keys/<project>/<task>.json` of the worktree,
/// one file per task, replaced whole by a rename after every run that
/// settles the task's key.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(crate) struct LastKey {
    /// The version of this form, 1.
    pub(crate) v: u32,
    /// The key.
    pub(crate) key: Key,
    /// The key document as JSON.
    pub(crate) document: Value,
    /// The input files the `inputs` field hashed.
    pub(crate) files: Vec<InputFile>,
    /// The values the extension gave to the `inputs` field.
    pub(crate) values: BTreeMap<String, String>,
}

impl LastKey {
    /// The form of `task`'s document.
    ///
    /// # Panics
    ///
    /// Never: a key document is JSON.
    pub(crate) fn of(task: &TaskDocument) -> Self {
        Self {
            v: 1,
            key: task.key(),
            document: serde_json::to_value(&task.document).expect("a key document is JSON"),
            files: task.files.clone(),
            values: task.values.clone(),
        }
    }

    /// The last document of `task` in the worktree at `workspace`, or `None`
    /// when there is none or it cannot be read.
    pub(crate) fn read(sys: &dyn Sys, workspace: &Path, task: &TaskAddress) -> Option<Self> {
        let bytes = sys.read(&path(workspace, task)).ok()?;
        serde_json::from_slice::<Self>(&bytes)
            .ok()
            .filter(|last| last.v == 1)
    }

    /// Keeps this as the last document of `task`, so that a reader sees the
    /// old file or the new one. It only informs `urepo task why`, so a failed
    /// write is dropped.
    ///
    /// # Panics
    ///
    /// Never: the document is JSON.
    pub(crate) fn write(&self, sys: &dyn Sys, workspace: &Path, task: &TaskAddress) {
        let path = path(workspace, task);
        let bytes = serde_json::to_vec(self).expect("a last key is JSON");
        let _dropped = urepo_sys::replace(sys, &path, &bytes);
    }
}

/// `.urepo/local/keys/<project>/<task>.json` in the worktree at
/// `workspace`; a project name's `/` makes folders.
fn path(workspace: &Path, task: &TaskAddress) -> PathBuf {
    machine_state::last_keys(workspace)
        .join(task.project.as_str())
        .join(format!("{}.json", task.task))
}
