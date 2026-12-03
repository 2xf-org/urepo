//! The one walk of the workspace: every folder, and the ones that hold a
//! project file.

use std::path::Path;

use urepo_sys::{Entry, Kind, Sys};

use crate::config::Configuration;
use crate::graph::graph_error::GraphError;
use crate::ignore::{EntryKind, IgnoreRules};
use crate::model::relative_path;

/// Folders the walk never enters: git's own, urepo's, and installed JavaScript
/// packages.
const SKIPPED: [&str; 3] = [".git", ".urepo", "node_modules"];

/// What the walk found. Folders are relative to the workspace root and
/// written with `/`; the root is the empty string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Walk {
    /// Every folder the walk entered, sorted, with the root first. The
    /// extensions look for their manifests in these.
    pub(crate) folders: Vec<String>,
    /// The folders that hold a project file, sorted, with the root first,
    /// whose project tables are in the root file.
    pub(crate) project_files: Vec<String>,
    /// The folders below the root that are workspaces of their own, which
    /// the walk does not enter, sorted.
    pub(crate) nested_workspaces: Vec<String>,
}

impl Walk {
    /// Whether `folder`, relative to the root, is in a nested workspace.
    pub(crate) fn in_nested_workspace(&self, folder: &str) -> bool {
        self.nested_workspaces
            .iter()
            .any(|nested| relative_path::inside(folder, nested))
    }
}

/// Walks the workspace at `root`, never into a folder that git ignores, a
/// hidden folder, `node_modules`, or a folder that is a workspace of its own
/// ([`Configuration::holds_workspace`]), and notes each folder and each
/// project file. Links are not followed.
///
/// # Errors
///
/// When a folder or an ignore file cannot be read.
pub(crate) fn walk(sys: &dyn Sys, root: &Path) -> Result<Walk, GraphError> {
    let mut found = Walk {
        folders: vec![String::new()],
        project_files: vec![String::new()],
        ..Walk::default()
    };
    let walker = Walker { sys, root };
    let mut rules = IgnoreRules::root(sys, root)?;
    // A folder that does not exist yet, such as one `urepo config init` is
    // about to fill, holds no folders.
    let entries = match walker.list_folder("") {
        Err(GraphError::Read {
            source: urepo_sys::Error::NotFound { .. },
            ..
        }) => return Ok(found),
        listed => listed?,
    };
    walker.visit_entries("", entries, &mut rules, &mut found)?;
    found.folders.sort();
    found.project_files.sort();
    found.nested_workspaces.sort();
    Ok(found)
}

/// The folders of the workspace at `root` that [`walk`] enters, which the
/// extensions are asked to discover projects in. `urepo config init` asks
/// before a root file exists, and the suite asks extensions directly.
///
/// # Errors
///
/// When a folder or an ignore file cannot be read.
pub fn folders(sys: &dyn Sys, root: &Path) -> Result<Vec<String>, GraphError> {
    Ok(walk(sys, root)?.folders)
}

/// Shared read-only context for one workspace walk.
struct Walker<'call> {
    sys: &'call dyn Sys,
    root: &'call Path,
}

impl Walker<'_> {
    /// Lists `folder` below `self.root`, attaching `GraphError::Read` on failure.
    fn list_folder(&self, folder: &str) -> Result<Vec<Entry>, GraphError> {
        let path = self.root.join(folder);
        self.sys
            .list(&path)
            .map_err(|source| GraphError::Read { path, source })
    }

    /// Walks the sorted `entries` of `folder`, descending depth-first into
    /// non-ignored child folders with one reusable [`IgnoreRules`] stack.
    fn visit_entries(
        &self,
        folder: &str,
        entries: Vec<Entry>,
        rules: &mut IgnoreRules,
        found: &mut Walk,
    ) -> Result<(), GraphError> {
        for entry in entries {
            let relative = relative_path::join(folder, &entry.name);
            match entry.kind {
                Kind::Folder => {
                    if entry.name.starts_with('.')
                        || SKIPPED.contains(&entry.name.as_str())
                        || rules.ignores_entry(&relative, EntryKind::Folder)
                    {
                        continue;
                    }
                    let child_entries = self.list_folder(&relative)?;
                    if has_entry(&child_entries, ".urepo")
                        && Configuration::holds_workspace(self.sys, &self.root.join(&relative))
                    {
                        found.nested_workspaces.push(relative);
                        continue;
                    }
                    found.folders.push(relative.clone());
                    let mark = rules.mark();
                    if has_entry(&child_entries, ".gitignore") {
                        rules.push_folder(self.sys, self.root, &relative)?;
                    }
                    let outcome = self.visit_entries(&relative, child_entries, rules, found);
                    rules.truncate(mark);
                    outcome?;
                }
                Kind::File => {
                    if rules.ignores_entry(&relative, EntryKind::File) {
                        continue;
                    }
                    if entry.name == Configuration::FILE_NAME && !folder.is_empty() {
                        found.project_files.push(folder.to_owned());
                    }
                }
                Kind::Link => {}
            }
        }
        Ok(())
    }
}

/// Whether sorted directory `entries` contain an entry named `name`.
fn has_entry(entries: &[Entry], name: &str) -> bool {
    entries
        .binary_search_by(|entry| entry.name.as_str().cmp(name))
        .is_ok()
}
