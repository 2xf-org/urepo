//! Which of the caller's variables a process sees.

use std::collections::BTreeMap;

use crate::host::OperatingSystem;
use crate::sys::Sys;

/// The variables of a process, built from the caller's. A process sees
/// none of the caller's variables that are not named here, so each
/// caller says which case it is in:
///
/// - [`none`](Self::none): a task, which starts from an empty environment
///   before adding `PATH`, `HOME`, `TMPDIR`, `LANG`, `TERM`, and declared
///   variables.
/// - [`only`](Self::only): a process whose answer is stored, such as an
///   extension's answer to `discover`, `tasks` or `inputs`, which must not
///   depend on a variable that nothing records, or one that must not see a
///   credential, such as git.
/// - [`all`](Self::all): a command of the release job or of the person's own
///   tooling, which sees what their shell would give it.
///
/// On Windows every subprocess also receives `SYSTEMROOT`, without which
/// programs cannot load system libraries.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Variables(BTreeMap<String, String>);

impl Variables {
    /// None of the caller's variables but the ones every process needs.
    #[must_use]
    pub fn none(sys: &dyn Sys) -> Self {
        let needed: &[&str] = match sys.platform().operating_system {
            OperatingSystem::Windows => &["SYSTEMROOT"],
            OperatingSystem::Linux | OperatingSystem::Macos => &[],
        };
        Self::default().with_caller(sys, needed)
    }

    /// The caller's variables among `names`, and the ones every process
    /// needs.
    #[must_use]
    pub fn only(sys: &dyn Sys, names: &[&str]) -> Self {
        Self::none(sys).with_caller(sys, names)
    }

    /// Every variable of the caller.
    #[must_use]
    pub fn all(sys: &dyn Sys) -> Self {
        Self(sys.variables().into_iter().collect())
    }

    /// Adds `name` with `value`, in place of a variable of that name.
    #[must_use]
    pub fn with(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.0.insert(name.into(), value.into());
        self
    }

    /// Adds each of `names` that the caller sets, in place of a variable of
    /// that name.
    #[must_use]
    pub fn with_caller(mut self, sys: &dyn Sys, names: &[&str]) -> Self {
        for &name in names {
            if let Some(value) = sys.variable(name) {
                self.0.insert(name.to_owned(), value);
            }
        }
        self
    }
}

impl From<Variables> for BTreeMap<String, String> {
    fn from(variables: Variables) -> Self {
        variables.0
    }
}
