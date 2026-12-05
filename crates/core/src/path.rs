//! Paths from the root of the repository, with `/` between names and `.` for
//! the root.

/// Whether `path` is `folder` or below it.
pub(crate) fn inside(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    folder == "." || path == folder || path.starts_with(&format!("{folder}/"))
}

/// `path` from `folder`, when `path` is below it.
pub(crate) fn below<'path>(path: &'path str, folder: &str) -> Option<&'path str> {
    if folder == "." {
        return Some(path);
    }
    path.strip_prefix(folder)?.strip_prefix('/')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_inside_its_folders_and_not_a_sibling() {
        assert!(inside("a/b", "a"));
        assert!(inside("a", "a"));
        assert!(inside("a", "."));
        assert!(!inside("ab", "a"));
    }

    #[test]
    fn a_path_below_a_folder_loses_its_prefix() {
        assert_eq!(below("c/index.html", "c"), Some("index.html"));
        assert_eq!(below("c/index.html", "."), Some("c/index.html"));
        assert_eq!(below("cd/index.html", "c"), None);
    }
}
