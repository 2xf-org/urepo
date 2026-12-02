//! The simulated world, in the manner of FoundationDB's simulation: one
//! seed fixes the clock, the order in which concurrent work proceeds, every
//! file and network answer, and every injected fault.

mod behaviour;
mod bucket;
mod check;
mod child;
mod faults;
mod files;
mod listener;
mod machine;
mod network;
mod processes;
mod service;
mod split_mix;
mod state;
mod timers;
mod trace;
mod world;

pub use behaviour::{Behaviour, Invocation};
pub use bucket::Bucket;
pub use check::{DEFAULT_SEEDS, check, seeds};
pub use faults::{Chance, Faults, Kill};
pub use files::Files;
pub use service::Service;
pub use trace::{Step, Trace};
pub use world::{Outcome, World};
