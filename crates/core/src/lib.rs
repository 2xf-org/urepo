//! The core of urepo: what needs no knowledge of a language, a host, or a
//! forge.
//!
//! Each folder reaches its neighbours only through the types of
//! `urepo-api`:
//!
//! - [`config`] reads `urepo.toml` into a [`Config`](urepo_api::Config).
//! - [`git`] lists the files of the repository and reads the commits of
//!   `main`, as a [`History`](urepo_api::History).
//! - [`project`] joins the answers of the language extensions with the file
//!   into the [`Project`](urepo_api::Project) list.
//! - [`task`] knows what changed, runs tasks in order, and keeps their
//!   results, as [`Tasks`](urepo_api::Tasks).
//! - [`deploy`] makes builds and deploys them through the environments,
//!   with the forge and the deploy extensions.
//! - [`tool`] gives each task its programs, as [`Tools`](urepo_api::Tools).
//! - [`service`] gives each worktree its ports, as
//!   [`Ports`](urepo_api::Ports).
//! - [`extension`] joins the extensions that ship with what the file gives,
//!   as [`Extensions`](urepo_api::Extensions).
//!
//! The modules at the top, such as `hash`, `links`, and `output`, hold what
//! more than one folder uses. [`checkout::Checkout`] is what a command read of a repository, and
//! each folder opens its parts from it.

pub mod checkout;
pub mod config;
pub mod deploy;
pub mod extension;
mod files;
pub mod git;
mod hash;
mod links;
mod output;
pub mod project;
pub mod service;
pub mod task;
pub mod tool;
mod words;
