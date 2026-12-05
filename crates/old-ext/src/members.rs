//! The members of a workspace that names them by globs.

use globset::GlobBuilder;

/// The result of expanding workspace-member globs against workspace folders.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Expanded {
    /// Folders matching an include glob and no `!` exclude glob, sorted.
    pub(crate) included: Vec<String>,
    /// Folders matching an include glob that a `!` exclude glob removed, sorted.
    pub(crate) excluded: Vec<String>,
}

/// Expands `patterns` against `folders`, returning the matched members and
/// the folders removed by `!` negation globs, each sorted. Globs are relative
/// to the base folder, and `*` does not cross a `/`. The base folder itself,
/// the empty string, is never a member of a glob.
///
/// # Errors
///
/// The text of the first pattern that is not a glob.
pub(crate) fn expand(folders: &[String], patterns: &[String]) -> Result<Expanded, String> {
    let mut included = Vec::new();
    let mut excluded = Vec::new();
    for pattern in patterns {
        let (negated, text) = match pattern.strip_prefix('!') {
            Some(rest) => (true, rest),
            None => (false, pattern.as_str()),
        };
        let text = text
            .strip_prefix("./")
            .unwrap_or(text)
            .trim_end_matches('/');
        let glob = GlobBuilder::new(text)
            .literal_separator(true)
            .build()
            .map_err(|error| format!("`{pattern}` is not a glob: {error}"))?;
        let matcher = glob.compile_matcher();
        if negated {
            excluded.push(matcher);
        } else {
            included.push(matcher);
        }
    }
    let mut members = Vec::new();
    let mut removed = Vec::new();
    for folder in folders {
        if folder.is_empty() || !included.iter().any(|glob| glob.is_match(folder.as_str())) {
            continue;
        }
        if excluded.iter().any(|glob| glob.is_match(folder.as_str())) {
            removed.push(folder.clone());
        } else {
            members.push(folder.clone());
        }
    }
    members.sort();
    removed.sort();
    Ok(Expanded {
        included: members,
        excluded: removed,
    })
}
