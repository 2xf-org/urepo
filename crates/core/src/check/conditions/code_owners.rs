//! The `CODEOWNERS` file: which paths have an owner.

use globset::{GlobBuilder, GlobMatcher};

/// The places GitHub reads `CODEOWNERS` from, in the order it prefers them.
pub(crate) const LOCATIONS: [&str; 3] = [".github/CODEOWNERS", "CODEOWNERS", "docs/CODEOWNERS"];

/// The rules of a `CODEOWNERS` file, in file order.
pub(crate) struct CodeOwners {
    rules: Vec<Rule>,
}

/// One compiled pattern line from `CODEOWNERS` and whether it names at least one owner.
struct Rule {
    matcher: GlobMatcher,
    owned: bool,
}

impl CodeOwners {
    /// Reads the file. A line that names no owner leaves its paths without
    /// one, and a pattern that is not valid is skipped, since GitHub skips it.
    pub(crate) fn parse(text: &str) -> Self {
        let rules = text
            .lines()
            .filter_map(|line| {
                let line = line.split('#').next().unwrap_or_default();
                let mut words = line.split_whitespace();
                let pattern = words.next()?;
                let owned = words.next().is_some();
                Some(Rule {
                    matcher: matcher(pattern)?,
                    owned,
                })
            })
            .collect();
        Self { rules }
    }

    /// Whether the last rule that matches `path` names an owner. A rule that
    /// matches a folder the path is under matches the path.
    pub(crate) fn owns(&self, path: &str) -> bool {
        let mut prefixes: Vec<&str> = path.match_indices('/').map(|(at, _)| &path[..at]).collect();
        prefixes.push(path);
        self.rules
            .iter()
            .rev()
            .find(|rule| prefixes.iter().any(|prefix| rule.matcher.is_match(prefix)))
            .is_some_and(|rule| rule.owned)
    }
}

/// The matcher for one pattern. A pattern with a `/` before its end is
/// anchored at the root; one without matches at any depth.
fn matcher(pattern: &str) -> Option<GlobMatcher> {
    let body = pattern.trim_start_matches('/').trim_end_matches('/');
    let anchored = pattern.starts_with('/') || body.contains('/');
    let glob = if anchored {
        body.to_owned()
    } else {
        format!("**/{body}")
    };
    GlobBuilder::new(&glob)
        .literal_separator(true)
        .build()
        .ok()
        .map(|glob| glob.compile_matcher())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_pattern_owns_every_file_below_it() {
        let owners = CodeOwners::parse("/.urepo/ @acme/owners\n");
        assert!(owners.owns(".urepo/releases/prod/hub.toml"));
        assert!(!owners.owns("urepo.toml"));
    }

    #[test]
    fn a_pattern_without_a_slash_matches_at_any_depth() {
        let owners = CodeOwners::parse("urepo.toml @acme/owners\n");
        assert!(owners.owns("urepo.toml"));
        assert!(owners.owns("hub/api/urepo.toml"));
    }

    #[test]
    fn the_last_matching_line_wins_and_a_line_without_an_owner_clears_it() {
        let owners = CodeOwners::parse("* @acme/all\n/urepo.toml\n");
        assert!(!owners.owns("urepo.toml"));
        assert!(owners.owns("README.md"));
    }

    #[test]
    fn comments_and_blank_lines_are_ignored() {
        let owners = CodeOwners::parse("# who\n\n/urepo.toml @ann # her\n");
        assert!(owners.owns("urepo.toml"));
    }

    #[test]
    fn a_star_does_not_cross_a_folder() {
        let owners = CodeOwners::parse("/hub/*.toml @ann\n");
        assert!(owners.owns("hub/urepo.toml"));
        assert!(!owners.owns("hub/api/urepo.toml"));
    }
}
