//! The answers of a language program, kept on the machine until a file that
//! the program read changes.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use urepo_api::{FindAnswer, TasksAnswer};
use urepo_sys::{Error, Sys};

use crate::hash;

/// What stands for a file that is not there.
const ABSENT: &str = "none";

/// The answers of one program for one repository.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Kept {
    /// What the answers hold for: the program, the question `find`, and the
    /// files of the repository.
    pub(crate) asked: String,
    /// Each file that the answer of `find` came from, from the root, with
    /// what stands for its content.
    pub(crate) read: BTreeMap<String, String>,
    /// The answer to `find`.
    pub(crate) find: FindAnswer,
    /// The answer to `tasks`, by the folder of the project.
    pub(crate) tasks: BTreeMap<String, TasksAnswer>,
}

impl Kept {
    /// The answer `find` to the question that `asked` stands for, with the
    /// content of each file that it came from now, or `None` when a file
    /// cannot be read.
    pub(crate) fn new(sys: &dyn Sys, root: &Path, asked: String, find: FindAnswer) -> Option<Self> {
        let read = contents(sys, root, &find.read)?;
        Some(Self {
            asked,
            read,
            find,
            tasks: BTreeMap::new(),
        })
    }

    /// The answers kept at `path` for the question that `asked` stands for,
    /// or `None` when there are none, when they are for another question,
    /// when they cannot be read, or when a file that they came from changed.
    pub(crate) fn open(sys: &dyn Sys, root: &Path, path: &Path, asked: &str) -> Option<Self> {
        let bytes = sys.read(path).ok()?;
        let kept: Self = serde_json::from_slice(&bytes).ok()?;
        if kept.asked != asked {
            return None;
        }
        let paths: Vec<String> = kept.read.keys().cloned().collect();
        (contents(sys, root, &paths)? == kept.read).then_some(kept)
    }

    /// Keeps the answers at `path`, in place of what is there.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub(crate) fn save(&self, sys: &dyn Sys, path: &Path) -> Result<(), Error> {
        let bytes = serde_json::to_vec(self).expect("kept answers are JSON");
        urepo_sys::replace(sys, path, &bytes)
    }
}

/// What stands for the content of each of `paths`, from `root`, or `None`
/// when one cannot be read.
fn contents(sys: &dyn Sys, root: &Path, paths: &[String]) -> Option<BTreeMap<String, String>> {
    let mut read = BTreeMap::new();
    for path in paths {
        let content = match sys.read(&root.join(path)) {
            Ok(bytes) => hash::bytes(&bytes),
            Err(Error::NotFound { .. }) => ABSENT.to_owned(),
            Err(_) => return None,
        };
        read.insert(path.clone(), content);
    }
    Some(read)
}
