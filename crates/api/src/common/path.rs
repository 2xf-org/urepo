//! Paths from the root of the repository, with `/` between names and `.` for
//! the root.

use globset::GlobBuilder;

/// `name` in `folder`.
#[must_use]
pub fn join(folder: &str, name: &str) -> String {
    if folder == "." {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// Whether `path` is `folder` or below it.
#[must_use]
pub fn inside(path: &str, folder: &str) -> bool {
    let folder = folder.trim_end_matches('/');
    folder == "." || path == folder || path.starts_with(&format!("{folder}/"))
}

/// Whether `path` names something below a folder: relative, not empty, not
/// `.`, and with no `..`. The outputs of a task are such paths from the
/// folder of its project.
#[must_use]
pub fn stays_below(path: &str) -> bool {
    let relative = !path.starts_with('/') && !path.starts_with('\\') && !path.contains(':');
    let parts: Vec<&str> = path.split(['/', '\\']).collect();
    relative
        && !path.trim().is_empty()
        && parts.iter().all(|part| *part != "..")
        && parts.iter().any(|part| !part.is_empty() && *part != ".")
}

/// `path` from `folder`, when `path` is below it.
#[must_use]
pub fn below<'path>(path: &'path str, folder: &str) -> Option<&'path str> {
    if folder == "." {
        return Some(path);
    }
    path.strip_prefix(folder)?.strip_prefix('/')
}

/// The folder that `target`, a relative path written in `folder`, names, or
/// `None` when it leaves the repository or is absolute.
#[must_use]
pub fn resolve(folder: &str, target: &str) -> Option<String> {
    let target = target.trim();
    if target.is_empty() || target.starts_with(['/', '\\']) || target.get(1..2) == Some(":") {
        return None;
    }
    let mut parts: Vec<&str> = folder.split('/').filter(|part| *part != ".").collect();
    for segment in target.split(['/', '\\']) {
        match segment {
            "" | "." => {}
            ".." => {
                parts.pop()?;
            }
            name => parts.push(name),
        }
    }
    Some(if parts.is_empty() {
        ".".to_owned()
    } else {
        parts.join("/")
    })
}

/// The folders among `folders` that the globs `members` name, less those
/// that `exclude` names. Globs are from `base`, and `*` does not cross a `/`.
///
/// # Errors
///
/// The first glob that is not a glob, with why.
pub fn members(
    base: &str,
    folders: &[String],
    members: &[String],
    exclude: &[String],
) -> Result<Vec<String>, String> {
    let matchers = |globs: &[String]| {
        globs
            .iter()
            .map(|glob| {
                let text = glob
                    .strip_prefix("./")
                    .unwrap_or(glob)
                    .trim_end_matches('/');
                GlobBuilder::new(text)
                    .literal_separator(true)
                    .build()
                    .map(|glob| glob.compile_matcher())
                    .map_err(|error| format!("{glob} is not a glob: {error}"))
            })
            .collect::<Result<Vec<_>, String>>()
    };
    let included = matchers(members)?;
    let excluded = matchers(exclude)?;
    let mut found = Vec::new();
    for folder in folders {
        let relative = if base == "." {
            Some(folder.as_str())
        } else {
            folder
                .strip_prefix(base)
                .and_then(|rest| rest.strip_prefix('/'))
        };
        let Some(relative) = relative.filter(|relative| *relative != ".") else {
            continue;
        };
        if included.iter().any(|glob| glob.is_match(relative))
            && !excluded.iter().any(|glob| glob.is_match(relative))
        {
            found.push(folder.clone());
        }
    }
    found.sort();
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_path_below_a_folder_stays_below_it() {
        for path in ["dist", "dist/assets", "./dist", "a.b/c"] {
            assert!(stays_below(path), "{path}");
        }
        for path in [
            "",
            " ",
            ".",
            "./",
            "..",
            "../a",
            "a/../../b",
            "/etc",
            "C:/x",
            "\\x",
        ] {
            assert!(!stays_below(path), "{path}");
        }
    }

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

    #[test]
    fn a_relative_path_resolves_from_its_folder() {
        assert_eq!(resolve("a", "../d"), Some("d".to_owned()));
        assert_eq!(
            resolve("apps/x", "../../libs/y/"),
            Some("libs/y".to_owned())
        );
        assert_eq!(resolve("a", ".."), Some(".".to_owned()));
        assert_eq!(resolve(".", "d"), Some("d".to_owned()));
        assert_eq!(resolve("a", "../.."), None);
        assert_eq!(resolve("a", "/abs"), None);
        assert_eq!(resolve("a", r"C:\x"), None);
    }

    #[test]
    fn member_globs_name_folders_below_their_base() {
        let folders = [
            ".",
            "packages",
            "packages/a",
            "packages/b",
            "packages/b/src",
            "tools",
        ]
        .map(str::to_owned);
        assert_eq!(
            members(
                ".",
                &folders,
                &["packages/*".to_owned()],
                &["packages/b".to_owned()]
            ),
            Ok(vec!["packages/a".to_owned()])
        );
        assert!(members(".", &folders, &["[".to_owned()], &[]).is_err());
    }
}
