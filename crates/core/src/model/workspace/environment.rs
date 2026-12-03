//! Environments and the gate settings they share with release tables.

use serde::Serialize;

use crate::model::names::name::EnvironmentName;
use crate::model::values::period::Period;
use crate::model::values::window::Window;

/// One link of the chain of environments.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Environment {
    /// The environment's name.
    pub name: EnvironmentName,
    /// The branch that feeds it, set only on the first environment.
    pub source: Option<String>,
    /// Whether every commit of the source branch that passes its checks is
    /// released without a release file and without approval.
    pub auto: bool,
    /// Whether people push to the source branch without a pull request, set
    /// only on the first environment. `urepo config check` then asks for no
    /// rule on the branch and notes who can change the release files.
    pub pushes: bool,
    /// The settings of its gates; `gates.after` is the preceding environment.
    pub gates: Gates,
}

/// The settings of the gates that an environment configures and a release
/// table may replace for one project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Gates {
    /// The environment whose live commit the gate *after* compares with, or
    /// `None` for the first environment.
    pub after: Option<EnvironmentName>,
    /// How long the commit has been live in `after`, at least.
    pub soak: Option<Period>,
    /// When a release may be applied, or `None` for any time.
    pub window: Option<Window>,
    /// How many approving reviews a release needs.
    pub approvals: u32,
    /// The GitHub accounts and teams whose reviews count.
    pub approvers: Vec<String>,
}

impl Gates {
    /// The settings of these gates that differ from `environment`'s, each as
    /// its key and value, such as `approvals 2`, for a release table that
    /// replaces some of its environment's.
    #[must_use]
    pub fn differences(&self, environment: &Self) -> Vec<String> {
        let mut found = Vec::new();
        if self.after != environment.after {
            let after = self
                .after
                .as_ref()
                .map_or_else(|| "none".to_owned(), ToString::to_string);
            found.push(format!("after {after}"));
        }
        if self.soak != environment.soak {
            let soak = self
                .soak
                .as_ref()
                .map_or_else(|| "none".to_owned(), ToString::to_string);
            found.push(format!("soak {soak}"));
        }
        if self.window != environment.window {
            found.push("its own window".to_owned());
        }
        if self.approvals != environment.approvals {
            found.push(format!("approvals {}", self.approvals));
        }
        if self.approvers != environment.approvers {
            found.push(format!("approvers {}", self.approvers.join(", ")));
        }
        found
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_settings_a_table_changes_are_differences() {
        let environment = Gates {
            approvals: 1,
            approvers: vec!["ann".to_owned()],
            ..Gates::default()
        };
        let table = Gates {
            approvals: 2,
            ..environment.clone()
        };
        assert_eq!(table.differences(&environment), ["approvals 2"]);
        assert!(environment.differences(&environment).is_empty());
    }
}
