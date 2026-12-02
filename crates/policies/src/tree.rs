//! Walking the files of the repository.

use std::fs;
use std::path::{Path, PathBuf};

/// The files of a folder tree.
#[derive(Debug)]
pub struct Tree;

impl Tree {
    /// Every file under `dir` with `extension`, in a stable order, leaving out each folder named
    /// in `skipped`. A folder that does not exist holds no file.
    ///
    /// # Panics
    ///
    /// If a folder entry cannot be read.
    #[must_use]
    pub fn files(dir: &Path, extension: &str, skipped: &[&str]) -> Vec<PathBuf> {
        let Ok(entries) = fs::read_dir(dir) else {
            return Vec::new();
        };
        let mut found = Vec::new();
        for entry in entries {
            let path = entry.expect("a folder entry must read").path();
            if path.is_dir() {
                let name = path.file_name().and_then(|name| name.to_str());
                if !name.is_some_and(|name| skipped.contains(&name)) {
                    found.extend(Self::files(&path, extension, skipped));
                }
            } else if path.extension().is_some_and(|actual| actual == extension) {
                found.push(path);
            }
        }
        found.sort();
        found
    }

    /// The text of `path`.
    ///
    /// # Panics
    ///
    /// If the file cannot be read as UTF-8.
    #[must_use]
    pub fn read(path: &Path) -> String {
        fs::read_to_string(path)
            .unwrap_or_else(|error| panic!("{} must read: {error}", path.display()))
    }
}
