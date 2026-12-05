//! A simulated GitHub: the REST endpoints that urepo's `github` extension
//! uses, over state that lives in the world.

#![expect(dead_code, reason = "test simulator keeps full endpoint model helpers")]

mod service;

pub(crate) use service::{GitHub, GitHubRun};
