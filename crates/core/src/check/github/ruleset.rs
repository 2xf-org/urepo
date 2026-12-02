//! Branch rulesets and classic branch protection rules returned by GitHub.

/// A ruleset of the repository or its organization, or the classic branch
/// protection, which the check treats alike.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ruleset {
    /// Its name, or `branch protection` for the classic kind.
    pub name: String,
    /// What it is.
    pub origin: RulesetOrigin,
    /// Whether it is enforced.
    pub enforcement: Enforcement,
    /// The branches it covers; `None` for a classic protection, which GitHub
    /// reports for one branch at a time.
    pub refs: Option<RefPatterns>,
    /// The accounts, roles and teams that may bypass it, each as GitHub
    /// words it. Empty when nobody is exempt.
    pub exempt: Vec<String>,
    /// What it requires of a pull request, when it requires one.
    pub pull_request: Option<PullRequestRule>,
}

/// What kind of record a [`Ruleset`] is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RulesetOrigin {
    /// A ruleset.
    Ruleset,
    /// The classic protection of one branch.
    BranchProtection,
}

/// Whether GitHub enforces a ruleset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Enforcement {
    /// It blocks what it forbids.
    Active,
    /// It only reports what it would block.
    Evaluate,
    /// It does nothing.
    Disabled,
}

/// The branches a ruleset names: `~DEFAULT_BRANCH`, `~ALL`, or patterns of
/// the form `refs/heads/release/*`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefPatterns {
    /// The branches it covers.
    pub include: Vec<String>,
    /// The branches it leaves out.
    pub exclude: Vec<String>,
}

/// The rule that requires a pull request.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PullRequestRule {
    /// How many approving reviews it requires.
    pub approvals: u32,
    /// Whether it requires a review from the code owners of the files the
    /// pull request changes.
    pub code_owners: bool,
}
