//! The contract of urepo.
//!
//! - The six primitives as types: [`Project`], [`Task`], [`Build`],
//!   [`Environment`], [`Service`], and [`Tool`].
//! - The four extension points as traits: [`Language`], [`Deploy`],
//!   [`Forge`], and [`Services`]. Each method is one question of its point.
//!   The questions of [`Language`] and [`Deploy`] are also JSON with a
//!   version, in [`question`], for an extension that is a program.
//! - The seams between the folders of the core: [`Config`] from `config/`,
//!   the [`Project`] list from `project/`, [`Tasks`] from `task/`, and
//!   [`History`] from `git/`.

mod build;
mod commit;
mod config;
mod deploy;
mod environment;
mod error;
mod extensions;
mod forge;
mod history;
mod language;
mod project;
pub mod question;
mod service;
mod services;
mod task;
mod tasks;
mod tool;

pub use build::Build;
pub use commit::{Commit, CommitError};
pub use config::{Config, LanguageConfig, ProjectConfig, TaskConfig};
pub use deploy::{BuildAnswer, BuildQuestion, Deploy, ProjectPlace, RunAnswer, RunQuestion};
pub use environment::Environment;
pub use error::ExtensionError;
pub use extensions::Extensions;
pub use forge::{DeployState, Deployment, Forge, ForgeFile, Mark, Marks, Request};
pub use history::{Change, History, HistoryError};
pub use language::{
    FindAnswer, FindQuestion, FoundLink, FoundProject, FoundTask, Language, TasksAnswer,
    TasksQuestion, Workspace,
};
pub use project::{Link, Project};
pub use service::Service;
pub use services::Services;
pub use task::{Task, TaskName, TaskNameError};
pub use tasks::{TaskOutcome, TaskRequest, Tasks};
pub use tool::Tool;
