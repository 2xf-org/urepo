//! Paths relative to the workspace root or to a project folder.
//!
//! Such a path is text written with `/` on every platform. Inside urepo
//! the root is the empty string; a view or a message shows it as `.`. A path
//! that a configuration file names is checked by [`check`].

use std::path::{Component, Path, PathBuf};

use serde::Serializer;

/// `path`, which is relative, written with `/`: each name of it, without
/// `.`.
#[must_use]
pub fn slashed(path: &Path) -> String {
    let names: Vec<_> = path
        .components()
        .filter_map(|component| match component {
            Component::Normal(name) => Some(name.to_string_lossy()),
            Component::ParentDir => Some("..".into()),
            Component::Prefix(_) | Component::RootDir | Component::CurDir => None,
        })
        .collect();
    names.join("/")
}

/// Whether `folder` names the workspace root: empty or `.`.
#[must_use]
pub fn is_root(folder: &str) -> bool {
    folder.is_empty() || folder == "."
}

/// `name` inside the relative `folder`, where the empty string or `.` is the
/// root.
#[must_use]
pub fn join(folder: &str, name: &str) -> String {
    if is_root(folder) {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// Whether the relative `path` is `folder` or lies inside it. Every path
/// lies inside the root, the empty string.
#[must_use]
pub fn inside(path: &str, folder: &str) -> bool {
    folder.is_empty()
        || path
            .strip_prefix(folder)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// A relative folder as views and messages show it: `.` for the root.
#[must_use]
pub fn shown(folder: &str) -> &str {
    if folder.is_empty() { "." } else { folder }
}

/// The inverse of [`shown`]: the empty string for `.`, otherwise `folder`.
#[must_use]
pub fn unshown(folder: &str) -> &str {
    if folder == "." { "" } else { folder }
}

/// `path` without `.` components, or `None` when it is absolute or contains
/// `..`.
#[must_use]
pub(crate) fn safe_relative(path: &Path) -> Option<PathBuf> {
    let mut safe = PathBuf::new();
    for component in path.components() {
        match component {
            Component::Normal(part) => safe.push(part),
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => return None,
        }
    }
    Some(safe)
}

/// Whether `text` is a path that a configuration file may name: relative,
/// written with `/`, and inside its folder, so not empty, not absolute, with
/// no `\`, and no empty, `.` or `..` segment.
///
/// # Errors
///
/// What is wrong with it, as a clause such as `it leaves its folder`.
pub fn check(text: &str) -> Result<(), &'static str> {
    let drive = text.as_bytes().get(1) == Some(&b':');
    if text.is_empty() {
        Err("it is empty")
    } else if text.starts_with('/') || drive {
        Err("it is absolute")
    } else if text.contains('\\') {
        Err("it is written with `\\` instead of `/`")
    } else if text.split('/').any(|part| part == "..") {
        Err("it leaves its folder")
    } else if text.split('/').any(|part| part.is_empty() || part == ".") {
        Err("it has an empty or `.` segment")
    } else {
        Ok(())
    }
}

/// Writes the relative `path` as [`slashed`] and [`shown`] give it, so that
/// a view shows `/` on every platform and `.` for the root.
///
/// # Errors
///
/// When the serializer refuses a string.
pub(crate) fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    serializer.serialize_str(shown(&slashed(path)))
}

/// Writes each relative path of `paths` as [`serialize`] does.
///
/// # Errors
///
/// When the serializer refuses a string.
pub(crate) fn serialize_all<S: Serializer>(
    paths: &[PathBuf],
    serializer: S,
) -> Result<S::Ok, S::Error> {
    serializer.collect_seq(paths.iter().map(|path| shown(&slashed(path)).to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_is_written_with_slashes_and_the_root_shown_as_a_dot() {
        assert_eq!(slashed(Path::new("./a/b")), "a/b");
        assert_eq!(slashed(Path::new("")), "");
        assert_eq!(shown(&slashed(Path::new(""))), ".");
        assert_eq!(join("", "urepo.toml"), "urepo.toml");
        assert_eq!(join("apps/web", "urepo.toml"), "apps/web/urepo.toml");
    }

    #[test]
    fn a_path_is_inside_its_folder_or_the_root() {
        assert!(inside("apps/web", ""));
        assert!(inside("apps/web", "apps/web"));
        assert!(inside("apps/web/src", "apps/web"));
        assert!(!inside("apps/website", "apps/web"));
    }

    #[test]
    fn a_configured_path_is_relative_with_slashes_and_stays_inside() {
        for good in ["src/**/*.rs", "Dockerfile", "dist", "a/b.json"] {
            assert_eq!(check(good), Ok(()), "{good}");
        }
        for bad in [
            "", "/etc", "C:/x", "a\\b", "../x", "a/../b", "./a", "a//b", "a/", ".",
        ] {
            assert!(check(bad).is_err(), "{bad}");
        }
    }
}
