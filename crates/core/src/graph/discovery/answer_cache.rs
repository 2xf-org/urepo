//! The extensions' last answers, kept in `.urepo/local/graph.json`.
//!
//! Each enabled extension has an entry with its `discover` answer, its
//! `tasks` answer for each folder it detects, and the BLAKE3 hash of every
//! file the entry depends on: the files its `discover` answer says it read,
//! its own file when it is a local extension, and, for a local extension
//! that detects by `[detect]` rather than a `discover` command, the file that
//! urepo's own walk found in each folder. The entry is reused while each of
//! those files hashes the same and, for detection by file, the walk finds
//! the same set of files, so a detection file in a new folder asks again even
//! though the extension never read that folder. A file that does not exist
//! hashes as absent, so a manifest that appears later asks again too. The document also records the enabled extensions with their key
//! schemas, so enabling, disabling or reordering an extension, or changing a
//! schema, makes every entry stale.
//!
//! The file is replaced whole: written under a new temporary name, then
//! renamed over the old one, so a reader sees the old document or the new.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use serde::{Deserialize, Serialize};
use urepo_sys::Sys;

use crate::extension::{DiscoverAnswer, TasksAnswer};
use crate::graph::graph_error::GraphError;
use crate::machine_state;
use crate::model::{ExtensionName, Hash};

/// The version of the document; another version is read as no document.
const VERSION: u32 = 1;

/// The cached answers of the enabled extensions.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct AnswerCache {
    v: u32,
    /// The enabled extensions, in order, with their key schemas.
    extensions: Vec<Stamp>,
    /// The entry of each extension.
    answers: BTreeMap<ExtensionName, Answers>,
}

/// An enabled extension and its key schema.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Stamp {
    /// The extension's name.
    pub(crate) name: ExtensionName,
    /// Its key schema.
    pub(crate) schema: u32,
}

/// One extension's answers and the hashes of the files they depend on.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Answers {
    /// Each file the answers depend on, relative to the workspace root, with
    /// `b3:<hex>` of its contents, or `None` when it did not exist.
    pub(crate) files: BTreeMap<String, Option<Hash>>,
    /// The `discover` answer, or `None` when the extension does not answer it.
    pub(crate) discover: Option<DiscoverAnswer>,
    /// The `tasks` answer for each detected folder.
    pub(crate) tasks: BTreeMap<String, Option<TasksAnswer>>,
}

impl AnswerCache {
    /// A document with no entries for `extensions`.
    pub(crate) fn new(extensions: Vec<Stamp>) -> Self {
        Self {
            v: VERSION,
            extensions,
            answers: BTreeMap::new(),
        }
    }

    /// The document in the workspace at `root`, or one with no entries when
    /// there is none, when it cannot be read as a document of this version,
    /// or when it was written for other extensions or schemas.
    ///
    /// # Errors
    ///
    /// When the file exists and cannot be read.
    pub(crate) fn read(
        sys: &dyn Sys,
        root: &Path,
        extensions: Vec<Stamp>,
    ) -> Result<Self, GraphError> {
        let path = machine_state::discovery_cache(root);
        let bytes = match sys.read(&path) {
            Ok(bytes) => bytes,
            Err(urepo_sys::Error::NotFound { .. }) => return Ok(Self::new(extensions)),
            Err(source) => return Err(GraphError::Read { path, source }),
        };
        match serde_json::from_slice::<Self>(&bytes) {
            Ok(stored) if stored.v == VERSION && stored.extensions == extensions => Ok(stored),
            _ => Ok(Self::new(extensions)),
        }
    }

    /// The entry of `extension` when every file it depends on hashes as it
    /// did, and those files are `fixed` plus either its `discover` answer's
    /// `read` or `when_no_discover` when the extension does not answer
    /// `discover`.
    ///
    /// # Errors
    ///
    /// When a file exists and cannot be read.
    pub(crate) fn fresh(
        &self,
        sys: &dyn Sys,
        root: &Path,
        extension: &ExtensionName,
        fixed: &BTreeSet<String>,
        when_no_discover: &BTreeSet<String>,
    ) -> Result<Option<&Answers>, GraphError> {
        let Some(answers) = self.answers.get(extension) else {
            return Ok(None);
        };
        let extra = match &answers.discover {
            Some(discover) => discover.read.iter().collect::<Vec<_>>(),
            None => when_no_discover.iter().collect::<Vec<_>>(),
        };
        let expected: BTreeSet<&String> = extra.into_iter().chain(fixed).collect();
        if !expected.iter().copied().eq(answers.files.keys()) {
            return Ok(None);
        }
        for (file, hash) in &answers.files {
            if hash_file(sys, root, file)? != *hash {
                return Ok(None);
            }
        }
        Ok(Some(answers))
    }

    /// Sets the entry of `extension`.
    pub(crate) fn insert(&mut self, extension: ExtensionName, answers: Answers) {
        self.answers.insert(extension, answers);
    }

    /// Writes the document in place of the old one.
    ///
    /// # Errors
    ///
    /// When the file cannot be written.
    pub(crate) fn write(&self, sys: &dyn Sys, root: &Path) -> Result<(), GraphError> {
        let path = machine_state::discovery_cache(root);
        let bytes = serde_json::to_vec(self).expect("the answers are plain data");
        urepo_sys::replace(sys, &path, &bytes).map_err(|source| GraphError::Write {
            path: path.clone(),
            source,
        })
    }
}

/// The hashes of `files`, relative to `root`.
///
/// # Errors
///
/// When a file exists and cannot be read.
pub(crate) fn hash_files<'file>(
    sys: &dyn Sys,
    root: &Path,
    files: impl IntoIterator<Item = &'file String>,
) -> Result<BTreeMap<String, Option<Hash>>, GraphError> {
    files
        .into_iter()
        .map(|file| Ok((file.clone(), hash_file(sys, root, file)?)))
        .collect()
}

/// `b3:<hex>` of the file's contents, or `None` when it does not exist.
fn hash_file(sys: &dyn Sys, root: &Path, file: &str) -> Result<Option<Hash>, GraphError> {
    let path = root.join(file);
    match sys.read(&path) {
        Ok(bytes) => Ok(Some(Hash::of(&bytes))),
        Err(urepo_sys::Error::NotFound { .. }) => Ok(None),
        Err(source) => Err(GraphError::Read { path, source }),
    }
}
