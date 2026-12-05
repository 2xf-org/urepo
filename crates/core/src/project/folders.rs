//! The folders where a language extension can look.

use std::collections::BTreeSet;

use urepo_api::path::inside;

/// Each folder that holds one of `files`, and each folder above it, with `.`
/// for the root, leaving out the folders below each of `ignore`.
pub(crate) fn folders(files: &[String], ignore: &[String]) -> Vec<String> {
    let mut folders = BTreeSet::from([".".to_owned()]);
    for file in files {
        let mut folder = file.as_str();
        while let Some((parent, _)) = folder.rsplit_once('/') {
            folders.insert(parent.to_owned());
            folder = parent;
        }
    }
    folders
        .into_iter()
        .filter(|folder| !ignore.iter().any(|ignored| inside(folder, ignored)))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_folder_above_a_file_is_listed_once() {
        let files = ["a/pyproject.toml", "a/src/app.py", "urepo.toml"].map(str::to_owned);
        assert_eq!(folders(&files, &[]), [".", "a", "a/src"]);
    }

    #[test]
    fn an_ignored_folder_and_what_is_below_it_are_left_out() {
        let files = ["a/x", "vendor/b/x", "vendors/x"].map(str::to_owned);
        assert_eq!(
            folders(&files, &["vendor".to_owned()]),
            [".", "a", "vendors"]
        );
    }
}
