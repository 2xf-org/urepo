//! The checks of `urepo config check` beyond file parsing: the graph, tools and
//! lock, images, store, and GitHub release conditions.
//!
//! Operational rules enforced here:
//!
//! - Continuous integration is a caller whose `GITHUB_ACTIONS` is `true`.
//! - A check that cannot run, because the token is missing or lacks a
//!   permission, is *not checked* and is never a pass. It does not fail the
//!   command unless the request asks for [`Strictness::Strict`].
//! - The main branch is the `source` of the first environment, or the
//!   repository's default branch when none names one.
//! - Because no key lists coding agents, the identity check flags bot accounts
//!   in `approvers` and verifies that every entry resolves.
//! - The urepo app is the one whose slug is in `UREPO_APP`, or `urepo`.
//!
//! `configuration/` holds checks of the workspace configuration beyond file
//! parsing (graph, tools and lock, images, store), `conditions/` holds the
//! GitHub release condition checks, `github/` defines [`Conditions`] and its
//! response types, and the folder root holds the view and entry function.

mod check;
mod conditions;
mod config_check_view;
mod configuration;
mod github;

// Entry functions.
pub use config_check_view::workspace;

// Views.
pub use config_check_view::ConfigCheckView;

// The types the views and the requests carry.
pub use check::{CheckStatus, Strictness};
pub use config_check_view::ConfigCheckRequest;
pub use github::account::{Account, AccountKind};
pub use github::conditions::Asked;
pub use github::deployment_environment::DeploymentEnvironment;
pub use github::installation::{Installation, RepositoryAccess};
pub use github::repository_facts::RepositoryFacts;
pub use github::ruleset::{Enforcement, PullRequestRule, RefPatterns, Ruleset, RulesetOrigin};
pub use github::unanswered::Unanswered;

// Capability traits.
pub use configuration::project_checks::ProjectChecks;
pub use github::conditions::Conditions;

// Exported for the suite, which tests these below the commands.
pub use check::{Check, CheckName};
