//! The domain rules of urepo. Each public module owns one concept, and its
//! `mod.rs` is that concept's public interface: call entry functions through
//! their module (`release::plan`) and import types unqualified.
//! `crates/core/modules.toml` enforces module layering.

mod actions;
pub mod check;
pub mod ci;
pub mod config;
mod error;
pub mod extension;
pub mod git;
pub mod graph;
pub mod ignore;
pub mod import;
pub mod init;
pub mod key;
mod machine_state;
pub mod model;
pub mod release;
pub mod run;
pub mod session;
pub mod stack;
pub mod store;
pub mod tool;

pub use error::{Error, ExitStatus, Exits, Fault};
