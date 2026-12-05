//! Folders from the root of the repository, with `/` between names and `.`
//! for the root.

use globset::GlobBuilder;

/// `name` in `folder`.
pub(crate) fn join(folder: &str, name: &str) -> String {
    if folder == "." {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

/// The folder that `target`, a relative path written in `folder`, names, or
/// `None` when it leaves the repository or is absolute.
pub(crate) fn resolve(folder: &str, target: &str) -> Option<String> {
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
pub(crate) fn members(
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
