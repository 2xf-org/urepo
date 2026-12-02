//! Input patterns of tasks and images.

use std::fmt::{self, Display};
use std::str::FromStr;

use crate::model::names::name::NameError;
use crate::model::relative_path;
use crate::model::text::text_serde;

/// One entry of `inputs`, or of the `context` of an image, relative to the
/// project folder. The patterns of a list apply in order, so an exclusion
/// removes files that earlier patterns added.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Pattern {
    /// `.`: the tree of the project.
    Project,
    /// `^`: the trees of every project the project depends on, directly or not.
    Dependencies,
    /// A glob of files to add, such as `**/*.{c,cc}`.
    Include(String),
    /// `!docs/**`: a glob of files to remove, written without its `!`.
    Exclude(String),
}

impl Pattern {
    /// The patterns that `inputs` and `context` hold when a file leaves them
    /// out: `[".", "^"]`.
    #[must_use]
    pub fn defaults() -> Vec<Self> {
        vec![Self::Project, Self::Dependencies]
    }
}

impl FromStr for Pattern {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let refuse = |reason: &str| NameError::new(text, "pattern", reason);
        let pattern = match text {
            "." => Self::Project,
            "^" => Self::Dependencies,
            "" => return Err(refuse("a pattern is not empty")),
            _ => match text.strip_prefix('!') {
                Some("" | "." | "^") => {
                    return Err(refuse("`!` is followed by a glob of files"));
                }
                Some(glob) => Self::Exclude(glob.to_owned()),
                None => Self::Include(text.to_owned()),
            },
        };
        if let Self::Include(glob) | Self::Exclude(glob) = &pattern
            && relative_path::check(glob).is_err()
        {
            return Err(refuse("a pattern stays inside the project folder"));
        }
        Ok(pattern)
    }
}

impl Display for Pattern {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Project => formatter.write_str("."),
            Self::Dependencies => formatter.write_str("^"),
            Self::Include(glob) => formatter.write_str(glob),
            Self::Exclude(glob) => write!(formatter, "!{glob}"),
        }
    }
}

text_serde!(Pattern);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pattern_reads_the_two_marks_and_exclusions() {
        let patterns: Vec<Pattern> = [".", "^", "!docs/**", "**/*.{c,cc}"]
            .iter()
            .map(|text| text.parse().unwrap())
            .collect();
        assert_eq!(
            patterns,
            [
                Pattern::Project,
                Pattern::Dependencies,
                Pattern::Exclude("docs/**".to_owned()),
                Pattern::Include("**/*.{c,cc}".to_owned()),
            ]
        );
        for pattern in patterns {
            assert_eq!(pattern.to_string().parse::<Pattern>().unwrap(), pattern);
        }
    }

    #[test]
    fn a_pattern_stays_inside_the_project() {
        for text in ["", "!", "!.", "/etc/passwd", "../other/**", "!a/../../b"] {
            assert!(text.parse::<Pattern>().is_err(), "{text:?} was accepted");
        }
    }
}
