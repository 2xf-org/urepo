//! The `inputs` field of a key: the files a task reads and the values its
//! extension adds.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use urepo_sys::{Entry, Kind, Sys};

use crate::config::Configuration;
use crate::ignore::{EntryKind, IgnoreRules};
use crate::key::canonical::{self, HashWriter};
use crate::key::input_cache::InputCache;
use crate::key::key_error::KeyError;
use crate::key::path_selector::PathSelector;
use crate::machine_state;
use crate::model::{Hash, Pattern, relative_path};

/// What decides a task's input files, as plain data so that the caller can
/// take it from the graph.
///
/// Folders are relative to the workspace root, and an empty path is the root
/// itself. The tree of a folder is every file under it that git does not
/// ignore and no nested project owns, without `.git`, without `.urepo` at
/// the workspace root, and without any folder that is a workspace of its own.
/// `.urepo` holds urepo's own files: the root file and the lock file reach
/// a key through the key document's own fields, not as input files.
///
/// Every file is read and hashed without relying on size or modification time
/// across commands.
#[derive(Clone, Copy, Debug)]
pub struct InputFiles<'a> {
    /// The absolute workspace root.
    pub workspace: &'a Path,
    /// The project folder, which the patterns are relative to.
    pub project: &'a Path,
    /// The folders of every project this one depends on, directly or not,
    /// which `^` takes the trees of.
    pub dependencies: &'a [PathBuf],
    /// The folders of every project of the workspace, so that a tree stops
    /// where a nested project begins.
    pub projects: &'a [PathBuf],
    /// The task's `inputs`, applied in order.
    pub patterns: &'a [Pattern],
    /// The task's own `outputs`, relative to the project folder. A file
    /// they select is never an input of the task, whatever selected it, so
    /// that a run's own results cannot change its next key where git does
    /// not ignore them. Other tasks' outputs stay inputs when a pattern
    /// selects them.
    pub outputs: &'a [String],
    /// Workspace files the task's extension adds, such as lock files,
    /// relative to the workspace root. A folder adds the files of its tree,
    /// and a missing path is left out.
    pub files: &'a [String],
    /// Values the task's extension adds, by name.
    pub values: &'a BTreeMap<String, String>,
}

/// One input file, as the inputs hash records it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct InputFile {
    /// The path relative to the workspace root, written with `/`.
    pub(crate) path: String,
    /// Whether the file has its executable bit set.
    pub(crate) executable: bool,
    /// The hash of its contents.
    pub(crate) hash: Hash,
}

impl InputFiles<'_> {
    /// The hash of the sorted input files with their executable bits and
    /// content hashes, and of the extension's values: the canonical JSON of
    /// `{"files": [{"executable", "hash", "path"}...], "values": {...}}`.
    ///
    /// # Errors
    ///
    /// When a pattern is not a glob, or the world refuses to list or read a
    /// file.
    pub fn hash(&self, sys: &dyn Sys) -> Result<Hash, KeyError> {
        Ok(Self::digest(&self.collect(sys)?, self.values))
    }

    /// Streams the canonical JSON of `{"files": [...], "values": {...}}`
    /// straight into BLAKE3, giving the same hash as [`InputFiles::hash`]
    /// without building an intermediate JSON tree.
    #[must_use]
    pub(crate) fn digest(files: &[InputFile], values: &BTreeMap<String, String>) -> Hash {
        let mut hasher = blake3::Hasher::new();
        let mut writer = HashWriter(&mut hasher);
        let _ = writer.write_all(b"{\"files\":[");
        for (index, file) in files.iter().enumerate() {
            if index > 0 {
                let _ = writer.write_all(b",");
            }
            let _ = writer.write_all(if file.executable {
                b"{\"executable\":true,\"hash\":\""
            } else {
                b"{\"executable\":false,\"hash\":\""
            });
            let _ = writer.write_all(Hash::PREFIX.as_bytes());
            let _ = writer.write_all(file.hash.digits().as_bytes());
            let _ = writer.write_all(b"\",\"path\":");
            canonical::write_json_str(&mut writer, &file.path);
            let _ = writer.write_all(b"}");
        }
        let _ = writer.write_all(b"],\"values\":{");
        for (index, (name, value)) in values.iter().enumerate() {
            if index > 0 {
                let _ = writer.write_all(b",");
            }
            canonical::write_json_str(&mut writer, name);
            let _ = writer.write_all(b":");
            canonical::write_json_str(&mut writer, value);
        }
        let _ = writer.write_all(b"}}");
        Hash::from_bytes(*hasher.finalize().as_bytes())
    }

    /// The input files, sorted by path, each read and hashed.
    ///
    /// # Errors
    ///
    /// As [`InputFiles::hash`].
    pub(crate) fn collect(&self, sys: &dyn Sys) -> Result<Vec<InputFile>, KeyError> {
        self.collect_cached(sys, &mut InputCache::default())
    }

    /// As [`InputFiles::collect`], reusing walked folder trees and file
    /// content hashes already held in `cache`.
    ///
    /// # Errors
    ///
    /// As [`InputFiles::hash`].
    pub(crate) fn collect_cached(
        &self,
        sys: &dyn Sys,
        cache: &mut InputCache,
    ) -> Result<Vec<InputFile>, KeyError> {
        let selected = self.select_cached(sys, cache)?;
        let mut files = Vec::with_capacity(selected.len());
        for path in selected {
            if let Some(entry) = cache.files.get(&path) {
                if let Some((executable, hash)) = *entry {
                    files.push(InputFile {
                        path,
                        executable,
                        hash,
                    });
                }
                continue;
            }
            let absolute = self.workspace.join(&path);
            let Some(metadata) = sys.metadata(&absolute)? else {
                cache.files.insert(path, None);
                continue;
            };
            if let Some(hash) = cache.reuse(&path, &metadata) {
                cache
                    .files
                    .insert(path.clone(), Some((metadata.executable, hash)));
                files.push(InputFile {
                    path,
                    executable: metadata.executable,
                    hash,
                });
                continue;
            }
            let bytes = match (metadata.kind, sys.read(&absolute)) {
                (_, Ok(bytes)) => bytes,
                // A link to a folder or to nothing is not a file to hash.
                (Kind::Link, Err(_)) => {
                    cache.files.insert(path, None);
                    continue;
                }
                (_, Err(error)) => return Err(error.into()),
            };
            let hash = Hash::of(&bytes);
            cache.remember(&path, &metadata, hash);
            cache
                .files
                .insert(path.clone(), Some((metadata.executable, hash)));
            files.push(InputFile {
                path,
                executable: metadata.executable,
                hash,
            });
        }
        Ok(files)
    }

    /// The paths of the input files relative to the workspace root, without
    /// reading them.
    ///
    /// `.` adds the project's tree and `^` the trees of its dependencies. A
    /// glob adds the files of the project's tree it selects, and a path
    /// without wildcards that names a file adds that file even when git
    /// ignores it or a nested project owns it. `!` removes the files under
    /// the project folder that its glob selects, and the task's own
    /// `outputs` remove what they select last. A glob after `/` does the same
    /// from the workspace root: it adds the files it selects of the tree of
    /// its folders before the first wildcard, and `!/` removes what it
    /// selects anywhere.
    ///
    /// # Errors
    ///
    /// As [`InputFiles::hash`].
    pub fn select(&self, sys: &dyn Sys) -> Result<BTreeSet<String>, KeyError> {
        self.select_cached(sys, &mut InputCache::default())
    }

    /// As [`InputFiles::select`], reusing walked trees already held in `cache`.
    fn select_cached(
        &self,
        sys: &dyn Sys,
        cache: &mut InputCache,
    ) -> Result<BTreeSet<String>, KeyError> {
        let project = relative_path::slashed(self.project);
        let mut selected = BTreeSet::new();
        for pattern in self.patterns {
            match pattern {
                Pattern::Project => {
                    selected.extend(self.cached_tree(sys, self.project, cache)?.iter().cloned());
                }
                Pattern::Dependencies => {
                    for folder in self.dependencies {
                        selected.extend(self.cached_tree(sys, folder, cache)?.iter().cloned());
                    }
                }
                Pattern::Include(glob) => {
                    let selector = self.selector(glob)?;
                    if let Some(literal) = selector.literal() {
                        let candidate = relative_path::join(&project, literal);
                        if let Some(metadata) = sys.metadata(&self.workspace.join(&candidate))?
                            && metadata.kind != Kind::Folder
                        {
                            selected.insert(candidate);
                            continue;
                        }
                    }
                    let chosen = self
                        .cached_tree(sys, self.project, cache)?
                        .iter()
                        .filter(|path| selector.selects(within(&project, path)));
                    selected.extend(chosen.cloned());
                }
                Pattern::Exclude(glob) => {
                    let selector = self.selector(glob)?;
                    selected.retain(|path| {
                        !relative_path::inside(path, &project)
                            || !selector.selects(within(&project, path))
                    });
                }
                Pattern::RootInclude(glob) => {
                    let selector = self.selector(glob)?;
                    if let Some(literal) = selector.literal()
                        && let Some(metadata) = sys.metadata(&self.workspace.join(literal))?
                        && metadata.kind != Kind::Folder
                    {
                        selected.insert(literal.to_owned());
                        continue;
                    }
                    // A pattern from the workspace root names workspace paths, so
                    // its walk crosses into nested projects.
                    let base = PathSelector::fixed_prefix(glob);
                    let chosen = self
                        .cached_whole_tree(sys, Path::new(&base), cache)?
                        .iter()
                        .filter(|path| selector.selects(path));
                    selected.extend(chosen.cloned());
                }
                Pattern::RootExclude(glob) => {
                    let selector = self.selector(glob)?;
                    selected.retain(|path| !selector.selects(path));
                }
            }
        }
        for file in self.files {
            let slashed = relative_path::slashed(Path::new(file));
            if let Some(entry) = cache.files.get(&slashed) {
                if entry.is_some() {
                    selected.insert(slashed);
                }
                continue;
            }
            match sys.metadata(&self.workspace.join(file))? {
                Some(metadata) if metadata.kind == Kind::Folder => {
                    let tree = self.cached_tree(sys, Path::new(&slashed), cache)?;
                    selected.extend(tree.iter().cloned());
                }
                Some(_) => {
                    selected.insert(slashed);
                }
                None => {}
            }
        }
        for glob in self.outputs {
            let selector = self.selector(glob)?;
            selected.retain(|path| {
                !relative_path::inside(path, &project) || !selector.selects(within(&project, path))
            });
        }
        selected.retain(|path| !machine_state::is_local(path));
        Ok(selected)
    }

    fn selector(&self, glob: &str) -> Result<PathSelector, KeyError> {
        PathSelector::new(glob).map_err(|reason| KeyError::Pattern {
            pattern: glob.to_owned(),
            project: relative_path::slashed(self.project),
            reason,
        })
    }

    /// Returns the sorted files of `folder`, walking it at most once per
    /// `cache`.
    fn cached_tree<'cache>(
        &self,
        sys: &dyn Sys,
        folder: &Path,
        cache: &'cache mut InputCache,
    ) -> Result<&'cache [String], KeyError> {
        if !cache.trees.contains_key(folder) {
            let walked = self.tree(sys, folder)?;
            cache.trees.insert(folder.to_path_buf(), walked);
        }
        Ok(cache.trees.get(folder).expect("the tree was just inserted"))
    }

    /// Returns the sorted files under `folder`, nested projects' files
    /// included, walking it at most once per `cache`.
    fn cached_whole_tree<'cache>(
        &self,
        sys: &dyn Sys,
        folder: &Path,
        cache: &'cache mut InputCache,
    ) -> Result<&'cache [String], KeyError> {
        if !cache.whole_trees.contains_key(folder) {
            let walked = self.walk(sys, folder, BTreeSet::new())?;
            cache.whole_trees.insert(folder.to_path_buf(), walked);
        }
        Ok(cache
            .whole_trees
            .get(folder)
            .expect("the tree was just inserted"))
    }

    /// The files of the tree of `folder`, relative to the workspace root,
    /// sorted by path.
    fn tree(&self, sys: &dyn Sys, folder: &Path) -> Result<Vec<String>, KeyError> {
        let nested = self
            .projects
            .iter()
            .filter(|project| project.as_path() != folder && project.starts_with(folder))
            .map(|project| relative_path::slashed(project))
            .collect();
        self.walk(sys, folder, nested)
    }

    /// The files under `folder` that git does not ignore, relative to the
    /// workspace root and sorted, leaving out the folders in `nested`.
    fn walk(
        &self,
        sys: &dyn Sys,
        folder: &Path,
        nested: BTreeSet<String>,
    ) -> Result<Vec<String>, KeyError> {
        let root = self.workspace.join(folder);
        if !sys
            .metadata(&root)?
            .is_some_and(|metadata| metadata.kind == Kind::Folder)
        {
            return Ok(Vec::new());
        }
        let start = relative_path::slashed(folder);
        let mut rules = IgnoreRules::above(sys, self.workspace, &start)?;
        let walk = Walk {
            sys,
            workspace: self.workspace,
            nested,
        };
        let mut files = Vec::new();
        let entries = sys.list(&root)?;
        walk.entries(&start, entries, &mut rules, &mut files)?;
        files.sort();
        Ok(files)
    }
}

/// A depth-first walk of one project tree, reusing a single mutable
/// [`IgnoreRules`] stack through `mark` and `truncate`.
struct Walk<'a> {
    sys: &'a dyn Sys,
    workspace: &'a Path,
    /// The folders of the projects nested in the tree.
    nested: BTreeSet<String>,
}

impl Walk<'_> {
    /// Walks `entries` already listed from `folder`, whose `.gitignore` is
    /// already loaded in `rules`.
    fn entries(
        &self,
        folder: &str,
        entries: Vec<Entry>,
        rules: &mut IgnoreRules,
        files: &mut Vec<String>,
    ) -> Result<(), KeyError> {
        for entry in entries {
            if entry.name == ".git" || (folder.is_empty() && entry.name == ".urepo") {
                continue;
            }
            let path = relative_path::join(folder, &entry.name);
            if entry.kind == Kind::Folder {
                if self.nested.contains(&path)
                    || machine_state::is_local(&path)
                    || rules.ignores_entry(&path, EntryKind::Folder)
                {
                    continue;
                }
                self.enter_child(&path, rules, files)?;
            } else if !rules.ignores_entry(&path, EntryKind::File) {
                files.push(path);
            }
        }
        Ok(())
    }

    /// Descends into child `folder`, inspecting its sorted listing before
    /// probing `.urepo` or `.gitignore` so folders without them avoid extra
    /// file opens.
    fn enter_child(
        &self,
        folder: &str,
        rules: &mut IgnoreRules,
        files: &mut Vec<String>,
    ) -> Result<(), KeyError> {
        let full = self.workspace.join(folder);
        let entries = self.sys.list(&full)?;
        if has_entry(&entries, ".urepo") && Configuration::holds_workspace(self.sys, &full) {
            return Ok(());
        }
        let mark = rules.mark();
        if has_entry(&entries, ".gitignore") {
            rules.push_folder(self.sys, self.workspace, folder)?;
        }
        let outcome = self.entries(folder, entries, rules, files);
        rules.truncate(mark);
        outcome
    }
}

/// Whether sorted directory `entries` contain an entry named `name`.
fn has_entry(entries: &[Entry], name: &str) -> bool {
    entries
        .binary_search_by(|entry| entry.name.as_str().cmp(name))
        .is_ok()
}

/// The workspace path `path` relative to `folder`, which holds it.
fn within<'path>(folder: &str, path: &'path str) -> &'path str {
    if folder.is_empty() {
        path
    } else {
        path.strip_prefix(folder)
            .and_then(|rest| rest.strip_prefix('/'))
            .unwrap_or(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Serialize)]
    struct InputsDocument<'a> {
        files: &'a [InputFile],
        values: &'a BTreeMap<String, String>,
    }

    #[test]
    fn streaming_digest_matches_canonical_json_hash() {
        let files = vec![
            InputFile {
                path: "a/\"quoted\"\\file.txt".to_owned(),
                executable: false,
                hash: Hash::of(b"first"),
            },
            InputFile {
                path: "b/run.sh".to_owned(),
                executable: true,
                hash: Hash::of(b"second"),
            },
            InputFile {
                path: "c/café\nline".to_owned(),
                executable: false,
                hash: Hash::of(b""),
            },
        ];
        let values = BTreeMap::from([
            ("z".to_owned(), "last".to_owned()),
            ("a\"b".to_owned(), "line\nvalue\\x".to_owned()),
        ]);
        let expected = Hash::of(
            canonical::to_string(&InputsDocument {
                files: &files,
                values: &values,
            })
            .as_bytes(),
        );
        assert_eq!(InputFiles::digest(&files, &values), expected);
        assert_eq!(
            InputFiles::digest(&[], &BTreeMap::new()),
            Hash::of(b"{\"files\":[],\"values\":{}}")
        );
    }
}
