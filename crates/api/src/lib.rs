//! The contract of urepo.
//!
//! Each module belongs to one track of the plan, and holds its primitives,
//! its extension point, and its seams:
//!
//! - `common`: [`Commit`], [`ExtensionError`], and [`path`], the small
//!   plain types that every track shares.
//! - `project`, `language`, and `config`: the Project primitive, the
//!   [`Language`] extension point, and [`Config`], what `urepo.toml` decides.
//! - `task`: the Task primitive, [`Tasks`], [`Keys`], [`Results`],
//!   [`Bucket`], and [`History`].
//! - `deploy` and `forge::deploy`: the Build and Environment primitives, the
//!   [`Deploy`] extension point, [`Builds`], and [`ForgeDeploys`].
//! - `forge::check`: [`ForgeChecks`]. [`Forge`] is a forge that answers both
//!   sides.
//! - `tool`: the Tool primitive, and [`Tools`].
//! - `service`: the Service primitive, the [`Services`] extension point, and
//!   [`Ports`].
//! - `extension`: [`Extensions`], and the JSON of the questions in
//!   [`question`], for an extension that is a program.

mod common;
mod config;
mod deploy;
mod extension;
mod forge;
mod language;
mod project;
mod service;
mod task;
mod tool;

pub use common::*;
pub use config::*;
pub use deploy::*;
pub use extension::*;
pub use forge::*;
pub use language::*;
pub use project::*;
pub use service::*;
pub use task::*;
pub use tool::*;
