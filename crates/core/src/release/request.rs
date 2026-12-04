//! A request: what a person asks a release to make live, and the record of
//! it that the extension holding the releases keeps.

use std::fmt::{self, Display};

use serde::Serialize;
use urepo_sys::Timestamp;

use crate::error::Error;
use crate::graph::{Graph, GraphError};
use crate::model::{Commit, EnvironmentName, Gate, ProjectName, ReleaseAddress};

/// The releases a request names: one project in an environment, or every
/// project of the environment.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Scope {
    /// The project, or `None` for every project of the environment.
    pub project: Option<ProjectName>,
    /// The environment.
    pub environment: EnvironmentName,
}

impl Scope {
    /// The word that stands for every project, in `all@<environment>`. No
    /// project with a release table has this name.
    pub const ALL: &'static str = "all";

    /// The scope of one release.
    #[must_use]
    pub fn of(address: &ReleaseAddress) -> Self {
        Self {
            project: Some(address.project.clone()),
            environment: address.environment.clone(),
        }
    }

    /// Reads `<project>@<environment>` or `all@<environment>`, without
    /// looking at a workspace.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let (project, environment) = text.split_once('@')?;
        Some(Self {
            project: match project {
                Self::ALL => None,
                name => Some(name.parse().ok()?),
            },
            environment: environment.parse().ok()?,
        })
    }

    /// The scope that `text` names in the workspace of `graph`.
    ///
    /// # Errors
    ///
    /// When `text` names no release of the workspace, or `all@` names an
    /// environment that no project releases to.
    pub fn resolve(graph: &Graph, text: &str) -> Result<Self, Error> {
        let Some(scope) = Self::parse(text).filter(|scope| scope.project.is_none()) else {
            return Ok(Self::of(&graph.release_address(text)?));
        };
        let released = graph
            .projects()
            .any(|project| project.releases.contains_key(&scope.environment));
        if released {
            Ok(scope)
        } else {
            Err(GraphError::NoReleases {
                environment: scope.environment,
            }
            .into())
        }
    }

    /// Whether the scope names the release `address`.
    #[must_use]
    pub fn covers(&self, address: &ReleaseAddress) -> bool {
        self.environment == address.environment
            && self
                .project
                .as_ref()
                .is_none_or(|project| *project == address.project)
    }
}

/// `<project>@<environment>`, or `all@<environment>`.
impl Display for Scope {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.project {
            Some(project) => write!(formatter, "{project}@{}", self.environment),
            None => write!(formatter, "{}@{}", Self::ALL, self.environment),
        }
    }
}

/// What a request asks for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Ask {
    /// The releases.
    #[serde(flatten)]
    pub scope: Scope,
    /// The commit to release, or `None` for the commit that was live in the
    /// preceding environment when the request was made.
    pub commit: Option<Commit>,
    /// The gate the request waives, and why.
    #[serde(rename = "override")]
    pub waiver: Option<Waiver>,
}

/// A gate a request waives, and why: `--override` and `--reason`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Waiver {
    /// The gate, which [`Gate::waivable`] allows.
    pub gate: Gate,
    /// Why, never blank.
    pub reason: String,
}

/// A request as the extension that holds the releases recorded it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Request {
    /// What it asks for.
    pub ask: Ask,
    /// The account that made it.
    pub actor: String,
    /// Its identifier. Later requests have greater ones.
    pub id: u64,
    /// When it was made.
    pub created: Timestamp,
    /// The head of the main branch when it was made.
    pub head: Commit,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scope_reads_back_what_it_writes() {
        for text in ["hub/api@prod", "all@qa"] {
            let scope = Scope::parse(text).expect("a scope");
            assert_eq!(scope.to_string(), text);
        }
        assert_eq!(Scope::parse("all@qa").expect("a scope").project, None);
        for text in ["hub", "@prod", "hub@", "hub@pr od"] {
            assert_eq!(Scope::parse(text), None, "{text}");
        }
    }

    #[test]
    fn all_covers_every_project_of_its_environment_alone() {
        let all = Scope::parse("all@qa").expect("a scope");
        let one = Scope::parse("hub@qa").expect("a scope");
        let address = |text: &str| text.parse::<ReleaseAddress>().expect("an address");
        assert!(all.covers(&address("hub@qa")) && all.covers(&address("web@qa")));
        assert!(!all.covers(&address("hub@prod")));
        assert!(one.covers(&address("hub@qa")) && !one.covers(&address("web@qa")));
    }
}
