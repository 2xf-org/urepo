//! The contract of urepo.
//!
//! - The six primitives as types: [`Project`], [`Task`], [`Build`],
//!   [`Environment`], [`Service`], and [`Tool`].
//! - The extension points as traits: [`Language`], [`Deploy`], [`Forge`],
//!   and [`Services`]. Each method is one question of its point. The questions of
//!   [`Language`] and [`Deploy`] are also JSON with a version, in
//!   [`question`], for an extension that is a program.
//! - The seams between the folders of the core: [`Config`] from `config/`,
//!   the [`Project`] list from `project/`, [`Tasks`] from `task/run/`,
//!   [`Keys`] from `task/change/`, [`Results`] from `task/cache/`,
//!   [`Builds`] from `deploy/build/`, [`Tools`] from `tool/`, [`Ports`] from
//!   `service/`, [`Extensions`] from `extension/`, and [`History`] from
//!   `git/`.
//! - Paths from the root of a repository, in [`path`], for the core and for
//!   each extension.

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
pub mod path;
mod project;
pub mod question;
mod service;
mod task;
mod tasks;
mod tool;

pub use build::{Build, Builds};
pub use commit::{Commit, CommitError};
pub use config::{
    CacheConfig, Config, DeployCommands, DeployConfig, FILE, LanguageConfig, ProjectConfig,
    ServicesConfig, TaskConfig, ToolSource,
};
pub use deploy::{BuildAnswer, BuildQuestion, Deploy, ProjectPlace, RunAnswer, RunQuestion};
pub use environment::Environment;
pub use error::ExtensionError;
pub use extensions::Extensions;
pub use forge::{DeployState, Deployment, Forge, ForgeFile, Mark, Marks, Request};
pub use history::{Change, History, HistoryError};
pub use language::{
    FindAnswer, FindQuestion, FoundLink, FoundProject, FoundTask, Language, TasksAnswer,
    TasksQuestion, Together, Workspace,
};
pub use project::{Link, Project};
pub use service::{
    Port, Ports, Service, ServiceState, ServiceStatus, Services, ServicesAnswer, ServicesOf,
    ServicesQuestion,
};
pub use task::{Task, TaskName, TaskNameError};
pub use tasks::{Key, Keys, Reason, Results, TaskOutcome, Tasks, TasksError, Waits};
pub use tool::{Pinned, Programs, Tool, Tools};
