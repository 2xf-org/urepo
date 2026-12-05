//! One glob of `inputs` or `outputs`, matched against paths relative to the
//! project folder.

use globset::{GlobBuilder, GlobMatcher};

use crate::model::relative_path;

/// A compiled glob. `*` stays within one folder and `**` crosses folders. A
/// glob without wildcards names a file, or a folder and everything in it.
#[derive(Clone, Debug)]
pub(crate) struct PathSelector {
    matcher: GlobMatcher,
    /// The glob as a plain path, when it has no wildcard.
    literal: Option<String>,
}

impl PathSelector {
    /// Compiles `glob`, or says why it is not one.
    pub(crate) fn new(glob: &str) -> Result<Self, String> {
        let glob = glob.strip_prefix("./").unwrap_or(glob);
        let glob = glob.strip_suffix('/').unwrap_or(glob);
        let matcher = GlobBuilder::new(glob)
            .literal_separator(true)
            .build()
            .map_err(|error| error.kind().to_string())?
            .compile_matcher();
        let literal =
            (!glob.contains(['*', '?', '[', ']', '{', '}', '\\'])).then(|| glob.to_owned());
        Ok(Self { matcher, literal })
    }

    /// The path the glob names when it has no wildcard.
    pub(crate) fn literal(&self) -> Option<&str> {
        self.literal.as_deref()
    }

    /// Whether the glob selects the file at `path`, relative to the project
    /// folder and written with `/`.
    pub(crate) fn selects(&self, path: &str) -> bool {
        self.matcher.is_match(path)
            || self
                .literal
                .as_deref()
                .is_some_and(|folder| relative_path::inside(path, folder))
    }

    /// The folders of `glob` before its first segment with a wildcard, or all
    /// of it when it has none, written with `/`.
    pub(crate) fn fixed_prefix(glob: &str) -> String {
        let glob = glob.strip_prefix("./").unwrap_or(glob);
        let glob = glob.strip_suffix('/').unwrap_or(glob);
        let fixed: Vec<&str> = glob
            .split('/')
            .take_while(|part| !part.contains(['*', '?', '[', ']', '{', '}', '\\']))
            .collect();
        fixed.join("/")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_star_stays_in_its_folder_and_two_stars_cross_folders() {
        let top = PathSelector::new("*.py").unwrap();
        let deep = PathSelector::new("**/*.py").unwrap();
        assert!(top.selects("a.py") && !top.selects("src/a.py"));
        assert!(deep.selects("a.py") && deep.selects("src/a.py"));
    }

    #[test]
    fn a_plain_path_selects_a_folder_and_what_it_holds() {
        let docs = PathSelector::new("docs").unwrap();
        assert!(docs.selects("docs") && docs.selects("docs/a/b.md"));
        assert!(!docs.selects("docsite/a.md"));
    }
}
