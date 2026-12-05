//! One check of `urepo config check` that is not about a file, and what it found.

use serde::Serialize;

/// The checks of `urepo config check` beyond the files, each under the name a
/// person reads in the output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckName {
    /// The configuration resolves into projects and tasks.
    Graph,
    /// Every tool a project resolves is in the catalog for this platform.
    Tools,
    /// The lock matches the tools and pins `urepo`.
    Lock,
    /// Each file an extension generates is what the configuration gives.
    Generated,
}

impl CheckName {
    /// The name as a person reads it in the text of `urepo config check`, such
    /// as `lock`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Tools => "tools",
            Self::Lock => "lock",
            Self::Generated => "generated",
        }
    }

    /// One-line summary of what the check asserts.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Graph => "the configuration resolves into projects and tasks",
            Self::Tools => "every tool is in the catalog for this platform",
            Self::Lock => "the lock matches the tools",
            Self::Generated => "each generated file matches the configuration",
        }
    }
}

/// How a check ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// Everything the check looks at holds.
    Passed,
    /// It found at least one problem.
    Failed,
}

/// One check, with its name, how it ended and why.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Check {
    /// The check's name.
    pub name: CheckName,
    /// What the check asserts.
    pub title: &'static str,
    /// How it ended.
    pub status: CheckStatus,
    /// What does not hold, one sentence each.
    pub problems: Vec<String>,
}

/// What a check collects while it runs.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    problems: Vec<String>,
}

impl Findings {
    /// Records something that does not hold.
    pub(crate) fn problem(&mut self, sentence: impl Into<String>) {
        self.problems.push(sentence.into());
    }

    /// The check `name` with what was collected.
    pub(crate) fn into_check(self, name: CheckName) -> Check {
        let status = if self.problems.is_empty() {
            CheckStatus::Passed
        } else {
            CheckStatus::Failed
        };
        Check {
            name,
            title: name.title(),
            status,
            problems: self.problems,
        }
    }
}
