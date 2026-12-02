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
    /// Base images are pinned by digest and their digest folder is ignored.
    Images,
    /// The remote store answers, and a laptop is not set to write to it.
    Store,
    /// Deployment credentials exist only in continuous integration.
    DeploymentCredentials,
    /// Named approvers resolve to real accounts or teams and never bots.
    AgentIdentity,
    /// The main branch and release files are protected by rulesets and `CODEOWNERS`.
    ProtectedMain,
    /// The urepo GitHub App is installed with the permissions releases need.
    UrepoApp,
}

impl CheckName {
    /// The name as a person reads it in the text of `urepo config check`, such
    /// as `protected-main`; JSON writes `protected_main`.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Graph => "graph",
            Self::Tools => "tools",
            Self::Lock => "lock",
            Self::Images => "images",
            Self::Store => "store",
            Self::DeploymentCredentials => "deployment-credentials",
            Self::AgentIdentity => "agent-identity",
            Self::ProtectedMain => "protected-main",
            Self::UrepoApp => "urepo-app",
        }
    }

    /// One-line summary of what the check asserts.
    #[must_use]
    pub const fn title(self) -> &'static str {
        match self {
            Self::Graph => "the configuration resolves into projects and tasks",
            Self::Tools => "every tool is in the catalog for this platform",
            Self::Lock => "the lock matches the tools and pins the running urepo",
            Self::Images => "base images are pinned by digest",
            Self::Store => "the remote store answers and a laptop never writes to it",
            Self::DeploymentCredentials => {
                "deployment credentials exist only in continuous integration"
            }
            Self::AgentIdentity => "coding agents have their own GitHub identity",
            Self::ProtectedMain => "the main branch and release files are protected",
            Self::UrepoApp => {
                "the urepo app is installed with permission to open pull requests, write \
                 comments, and write deployment records"
            }
        }
    }
}

/// How a check ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    /// Everything the check looks at holds, and it looked at everything.
    Passed,
    /// It found at least one problem.
    Failed,
    /// It found no problem, but could not look at something: a token or a
    /// permission it needs is missing. This is never a pass.
    NotChecked,
}

/// What `urepo config check` makes of the items that were not checked.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Strictness {
    /// Items that were not checked are printed and do not fail the command.
    #[default]
    Lenient,
    /// Each item that was not checked counts as a problem.
    Strict,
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
    /// What could not be looked at, each with what is needed to look.
    pub not_checked: Vec<String>,
    /// What a person should know that is neither: a variable that was
    /// deliberately left alone, a question the token cannot ask.
    pub notes: Vec<String>,
}

/// What a check collects while it runs.
#[derive(Debug, Default)]
pub(crate) struct Findings {
    problems: Vec<String>,
    not_checked: Vec<String>,
    notes: Vec<String>,
}

impl Findings {
    /// Records something that does not hold.
    pub(crate) fn problem(&mut self, sentence: impl Into<String>) {
        self.problems.push(sentence.into());
    }

    /// Records something that could not be looked at.
    pub(crate) fn not_checked(&mut self, sentence: impl Into<String>) {
        self.not_checked.push(sentence.into());
    }

    /// Records a remark that does not change the outcome.
    pub(crate) fn note(&mut self, sentence: impl Into<String>) {
        self.notes.push(sentence.into());
    }

    /// The check `name` with what was collected.
    pub(crate) fn into_check(self, name: CheckName) -> Check {
        let status = if !self.problems.is_empty() {
            CheckStatus::Failed
        } else if !self.not_checked.is_empty() {
            CheckStatus::NotChecked
        } else {
            CheckStatus::Passed
        };
        Check {
            name,
            title: name.title(),
            status,
            problems: self.problems,
            not_checked: self.not_checked,
            notes: self.notes,
        }
    }
}
