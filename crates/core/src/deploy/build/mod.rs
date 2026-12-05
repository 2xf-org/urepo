//! Builds: make a build one time, find it again, keep it on this machine
//! and in the bucket of `[cache]`, and place `{context}`, as
//! [`Builds`](urepo_api::Builds).

mod bucket;
mod local;

pub use local::Local;
