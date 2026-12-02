//! The walk of the workspace for project files and detected files.

use std::collections::BTreeMap;
use std::path::Path;

use urepo_sys::{Entry, Kind, Sys};

use crate::config::Configuration;
use crate::graph::graph_error::GraphError;
use crate::ignore::{EntryKind, IgnoreRules};
use crate::model::{ExtensionName, relative_path};

/// Folders the walk never enters: git's own, urepo's, and installed JavaScript
/// packages.
const SKIPPED: [&str; 3] = [".git", ".urepo", "node_modules"];

/// What the walk found. Folders are relative to the workspace root and
/// written with `/`; the root is the empty string.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Walk {
    /// The folders that hold a project file, sorted, with the root first,
    /// whose project tables are in the root file.
    pub(crate) project_files: Vec<String>,
    /// For each extension of `detect`, the folders that hold its file, sorted.
    pub(crate) detected: BTreeMap<ExtensionName, Vec<String>>,
    /// For each extension of `watch`, the relative paths of every watched
    /// manifest file found in the workspace, sorted.
    pub(crate) watched: BTreeMap<ExtensionName, Vec<String>>,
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

/// Walks the workspace at `root`, never into a folder that git ignores or
/// that is a workspace of its own ([`Configuration::holds_workspace`]), and
/// notes each project file, each folder that holds a file of `detect` (for
/// local `[detect]` extensions), and each relative path matching `watch`
/// (for extensions that declare `detect_files`). Links are not followed.
///
/// # Errors
///
/// When a folder or an ignore file cannot be read.
pub(crate) fn walk(
    sys: &dyn Sys,
    root: &Path,
    detect: &BTreeMap<ExtensionName, String>,
    watch: &BTreeMap<ExtensionName, Vec<String>>,
) -> Result<Walk, GraphError> {
    let mut found = Walk {
        project_files: vec![String::new()],
        ..Walk::default()
    };
    let walker = Walker {
        sys,
        root,
        detect,
        watch,
    };
    let mut rules = IgnoreRules::root(sys, root)?;
    let entries = walker.list_folder("")?;
    walker.visit_entries("", entries, &mut rules, &mut found)?;
    found.project_files.sort();
    found.nested_workspaces.sort();
    for folders in found.detected.values_mut() {
        folders.sort();
    }
    for files in found.watched.values_mut() {
        files.sort();
    }
    Ok(found)
}

/// Shared read-only context for one workspace walk.
struct Walker<'call> {
    sys: &'call dyn Sys,
    root: &'call Path,
    detect: &'call BTreeMap<ExtensionName, String>,
    watch: &'call BTreeMap<ExtensionName, Vec<String>>,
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
                    for (extension, file) in self.detect {
                        if entry.name == *file {
                            found
                                .detected
                                .entry(extension.clone())
                                .or_default()
                                .push(folder.to_owned());
                        }
                    }
                    for (extension, files) in self.watch {
                        if files.contains(&entry.name) {
                            found
                                .watched
                                .entry(extension.clone())
                                .or_default()
                                .push(relative.clone());
                        }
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
