//! Names, which a shell takes without quoting.
//!
//! A name is one or more segments. A segment starts with an ASCII letter or
//! digit and continues with ASCII letters, digits, `-`, `_` and `.`, up to 64
//! characters. A project name joins segments with `/`; every other name is one
//! segment. Names are case-sensitive.

use std::fmt::{self, Display};
use std::str::FromStr;

use thiserror::Error;

use crate::model::text::text_serde;

/// The longest segment a name may have.
const MAX_SEGMENT: usize = 64;

/// Why a name, an address, or another value written as text is refused.
#[derive(Clone, Debug, PartialEq, Eq, Error)]
#[error("`{text}` is not a valid {what}: {reason}")]
pub struct NameError {
    /// The text as written.
    pub text: String,
    /// What the text was meant to be, such as `project name`.
    pub what: &'static str,
    /// What is wrong with it.
    pub reason: String,
}

impl NameError {
    /// The error for `text`, meant as `what`, refused for `reason`.
    #[must_use]
    pub fn new(text: &str, what: &'static str, reason: impl Into<String>) -> Self {
        Self {
            text: text.to_owned(),
            what,
            reason: reason.into(),
        }
    }
}

/// Checks one segment of a name.
fn check_segment(segment: &str, text: &str, what: &'static str) -> Result<(), NameError> {
    let mut characters = segment.chars();
    match characters.next() {
        None => return Err(NameError::new(text, what, "it has an empty part")),
        Some(first) if !first.is_ascii_alphanumeric() => {
            return Err(NameError::new(
                text,
                what,
                "each part starts with a letter or a digit",
            ));
        }
        Some(_) => {}
    }
    if let Some(character) = characters.find(|character| !is_name_character(*character)) {
        return Err(NameError::new(
            text,
            what,
            format!("`{character}` is not a letter, a digit, `-`, `_` or `.`"),
        ));
    }
    if segment.len() > MAX_SEGMENT {
        return Err(NameError::new(
            text,
            what,
            format!("each part has at most {MAX_SEGMENT} characters"),
        ));
    }
    Ok(())
}

/// Whether `character` may continue a segment.
const fn is_name_character(character: char) -> bool {
    character.is_ascii_alphanumeric() || matches!(character, '-' | '_' | '.')
}

/// Defines a name of one segment.
macro_rules! segment_name {
    ($(#[$doc:meta])* $name:ident, $what:literal) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(String);

        impl $name {
            /// The name as written.
            #[must_use]
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl FromStr for $name {
            type Err = NameError;

            fn from_str(text: &str) -> Result<Self, NameError> {
                check_segment(text, text, $what)?;
                Ok(Self(text.to_owned()))
            }
        }

        impl Display for $name {
            fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str(&self.0)
            }
        }

        text_serde!($name);
    };
}

segment_name!(
    /// The name of a workspace, such as `cloud`, used in stack and network names.
    WorkspaceName,
    "workspace name"
);
segment_name!(
    /// The name of a task within its project, such as `test`.
    TaskName,
    "task name"
);
segment_name!(
    /// The name of an environment, such as `prod`.
    EnvironmentName,
    "environment name"
);
segment_name!(
    /// The name of one copy of a project in an environment, such as `clinic-a`.
    InstanceName,
    "instance name"
);
segment_name!(
    /// The name of a contract, such as `hub-portal`.
    ContractName,
    "contract name"
);
segment_name!(
    /// The name of an extension, such as `cargo` or `cmake`.
    ExtensionName,
    "extension name"
);
segment_name!(
    /// The name of an image of a project, such as `hub-backend-test`.
    ImageName,
    "image name"
);
segment_name!(
    /// The name of a tool, such as `python`.
    ToolName,
    "tool name"
);
segment_name!(
    /// The name of a port a stack publishes, such as `api`.
    PortName,
    "port name"
);

/// The name of a project: segments joined by `/`, such as `hub/api`.
///
/// A parent name selects the parent and every project below it, so `hub`
/// selects `hub` and `hub/api` but not `hubble`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ProjectName(String);

impl ProjectName {
    /// The name as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The segments of the name, from the top.
    pub fn segments(&self) -> impl Iterator<Item = &str> {
        self.0.split('/')
    }

    /// Whether this name selects `other`: it is `other`, or a parent of it.
    #[must_use]
    pub fn selects(&self, other: &Self) -> bool {
        match other.0.strip_prefix(&self.0) {
            Some(rest) => rest.is_empty() || rest.starts_with('/'),
            None => false,
        }
    }

    /// The name of the project in `folder`, a path relative to the workspace
    /// root written with `/`, after removing the longest of `roots` that is a
    /// whole-segment prefix of it. A folder equal to a root keeps its
    /// whole path.
    ///
    /// # Errors
    ///
    /// When what remains is not a valid project name, such as a folder name
    /// with a space or the workspace root itself.
    pub fn from_folder(folder: &str, roots: &[String]) -> Result<Self, NameError> {
        let stripped = roots
            .iter()
            .filter_map(|root| folder.strip_prefix(root.as_str())?.strip_prefix('/'))
            .filter(|rest| !rest.is_empty())
            .min_by_key(|rest| rest.len());
        stripped.unwrap_or(folder).parse()
    }
}

impl FromStr for ProjectName {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        for segment in text.split('/') {
            check_segment(segment, text, "project name")?;
        }
        Ok(Self(text.to_owned()))
    }
}

impl Display for ProjectName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

/// The name of a variable of a task's environment, such as `HUB_ENVIRONMENT`:
/// an ASCII letter or `_`, then ASCII letters, digits and `_`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct VariableName(String);

impl VariableName {
    /// The name as written.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for VariableName {
    type Err = NameError;

    fn from_str(text: &str) -> Result<Self, NameError> {
        let mut characters = text.chars();
        let starts_well = characters
            .next()
            .is_some_and(|first| first.is_ascii_alphabetic() || first == '_');
        if !starts_well || !characters.all(|next| next.is_ascii_alphanumeric() || next == '_') {
            return Err(NameError::new(
                text,
                "variable name",
                "it starts with a letter or `_` and holds only letters, digits and `_`",
            ));
        }
        Ok(Self(text.to_owned()))
    }
}

impl Display for VariableName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

text_serde!(ProjectName, VariableName);

#[cfg(test)]
mod tests {
    use super::*;

    fn project(text: &str) -> ProjectName {
        text.parse().unwrap()
    }

    #[test]
    fn a_name_takes_letters_digits_and_three_marks() {
        assert!("clinic-a".parse::<InstanceName>().is_ok());
        assert!("v1.2_rc".parse::<TaskName>().is_ok());
        assert!("Build".parse::<TaskName>().is_ok());
    }

    #[test]
    fn a_name_that_a_shell_would_need_quoted_is_refused() {
        for text in [
            "",
            "has space",
            "a$b",
            "a*b",
            "a'b",
            "-flag",
            ".hidden",
            "a:b",
            "a/b",
        ] {
            assert!(text.parse::<TaskName>().is_err(), "{text:?} was accepted");
        }
    }

    #[test]
    fn a_segment_has_at_most_64_characters() {
        assert!("a".repeat(64).parse::<ToolName>().is_ok());
        assert!("a".repeat(65).parse::<ToolName>().is_err());
    }

    #[test]
    fn a_project_name_is_segments_joined_by_slashes() {
        assert_eq!(
            project("hub/api").segments().collect::<Vec<_>>(),
            ["hub", "api"]
        );
        for text in ["/hub", "hub/", "hub//api", "hub/.api"] {
            assert!(
                text.parse::<ProjectName>().is_err(),
                "{text:?} was accepted"
            );
        }
    }

    #[test]
    fn a_parent_name_selects_itself_and_every_project_below_it() {
        assert!(project("hub").selects(&project("hub")));
        assert!(project("hub").selects(&project("hub/api")));
        assert!(project("hub").selects(&project("hub/api/v2")));
        assert!(!project("hub").selects(&project("hubble")));
        assert!(!project("hub/api").selects(&project("hub")));
    }

    #[test]
    fn a_folder_loses_the_longest_root_that_prefixes_it() {
        let roots = ["apps".to_owned(), "apps/service".to_owned()];
        let name = ProjectName::from_folder("apps/service/hub/api", &roots).unwrap();
        assert_eq!(name, project("hub/api"));
        let name = ProjectName::from_folder("apps/misc", &roots).unwrap();
        assert_eq!(name, project("misc"));
        let name = ProjectName::from_folder("applications/x", &roots).unwrap();
        assert_eq!(name, project("applications/x"));
        let name = ProjectName::from_folder("apps", &roots).unwrap();
        assert_eq!(name, project("apps"));
    }

    #[test]
    fn a_variable_name_follows_the_shell() {
        assert!("HUB_ENVIRONMENT".parse::<VariableName>().is_ok());
        assert!("_private".parse::<VariableName>().is_ok());
        for text in ["", "1ST", "A-B", "A.B"] {
            assert!(
                text.parse::<VariableName>().is_err(),
                "{text:?} was accepted"
            );
        }
    }
}
