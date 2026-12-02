//! The files an import edits, read once and rendered once.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use toml_edit::DocumentMut;
use urepo_sys::Sys;

use crate::import::config_import_view::ChangeAction;
use crate::import::import_error::ImportError;

/// One file: its text as read, and the document edited in place.
struct Edited {
    original: Option<String>,
    document: DocumentMut,
}

/// The TOML files of a workspace that an import reads and edits, by path
/// relative to the workspace root. Editing a document keeps its comments, so
/// what is rendered differs from what was read only where the import wrote.
pub(crate) struct EditedFiles<'call> {
    sys: &'call dyn Sys,
    root: &'call Path,
    files: BTreeMap<PathBuf, Edited>,
}

impl<'call> EditedFiles<'call> {
    /// No file read yet.
    pub(crate) fn new(sys: &'call dyn Sys, root: &'call Path) -> Self {
        Self {
            sys,
            root,
            files: BTreeMap::new(),
        }
    }

    /// The document at `relative`, empty and new when the file does not
    /// exist.
    pub(crate) fn edit(&mut self, relative: &Path) -> Result<&mut DocumentMut, ImportError> {
        if !self.files.contains_key(relative) {
            let edited = self.read(relative)?;
            self.files.insert(relative.to_path_buf(), edited);
        }
        Ok(&mut self
            .files
            .get_mut(relative)
            .expect("the file was inserted above")
            .document)
    }

    /// Reads an existing source TOML file such as `mise.toml` without tracking
    /// it for editing.
    ///
    /// # Errors
    ///
    /// [`ImportError::NoMise`] when the file does not exist.
    pub(crate) fn read_existing(&self, relative: &Path) -> Result<DocumentMut, ImportError> {
        let edited = self.read(relative)?;
        if edited.original.is_none() {
            return Err(ImportError::NoMise {
                path: self.root.join(relative),
            });
        }
        Ok(edited.document)
    }

    /// The files whose text differs from what was read, with their new text.
    pub(crate) fn changed(&self) -> Vec<(PathBuf, String, ChangeAction)> {
        self.files
            .iter()
            .filter_map(|(path, edited)| {
                let text = edited.document.to_string();
                match &edited.original {
                    Some(original) if *original == text => None,
                    Some(_) => Some((path.clone(), text, ChangeAction::Edit)),
                    None if text.is_empty() => None,
                    None => Some((path.clone(), text, ChangeAction::Create)),
                }
            })
            .collect()
    }

    fn read(&self, relative: &Path) -> Result<Edited, ImportError> {
        let path = self.root.join(relative);
        let original = match self.sys.read(&path) {
            Ok(bytes) => Some(String::from_utf8(bytes).map_err(|_| ImportError::NotToml {
                path: path.clone(),
                reason: "the file is not UTF-8".to_owned(),
            })?),
            Err(urepo_sys::Error::NotFound { .. }) => None,
            Err(source) => return Err(ImportError::Io { path, source }),
        };
        let document = original
            .as_deref()
            .unwrap_or_default()
            .parse::<DocumentMut>()
            .map_err(|error| ImportError::NotToml {
                path,
                reason: error.to_string(),
            })?;
        Ok(Edited { original, document })
    }
}
