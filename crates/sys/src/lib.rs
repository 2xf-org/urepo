//! The seam between urepo and the world.
//!
//! This is the only crate that may read a clock, open a file, start a process,
//! open a network connection, or draw a random number. Every other crate
//! reaches the world through [`Sys`], which has two implementations:
//!
//! - [`real::Real`], the machine `urepo` runs on. The binary's whole `main` is
//!   [`real::run`].
//! - `sim::World`, a machine and its services simulated from one seed, which
//!   runs a program with `sim::World::run`. Tests run a scenario over many
//!   seeds with `sim::check`. It exists only with the `sim` feature, which
//!   only dev-dependencies enable.
//!
//! A third, [`Overlay`], answers a few questions differently from the world
//! beneath it and forwards the rest. No other crate implements [`Sys`].

#![allow(
    clippy::disallowed_macros,
    clippy::disallowed_methods,
    clippy::disallowed_types,
    reason = "the seam: this crate is where urepo reaches the world"
)]

mod clock;
mod error;
mod file;
mod host;
mod http;
mod lines;
mod overlay;
mod process;
pub mod real;
mod replace;
mod signal;
#[cfg(feature = "sim")]
pub mod sim;
mod sys;
mod variables;

pub use clock::{Instant, Timestamp, TimestampError};
pub use error::{Error, Result};
pub use file::{Created, Entry, Found, Kind, MODE_BITS, Metadata, Put};
pub use host::{Architecture, OperatingSystem, Platform, UnknownPlatform};
pub use http::{Method, Request, Response, percent_decode, percent_encode, percent_encode_path};
pub use lines::Lines;
pub use overlay::Overlay;
pub use process::{Child, Chunk, Command, Exit, Finished, Input, Output, Stream};
pub use replace::{PARTIAL, partial, place_folder, remove_stale_partials, replace};
pub use signal::Signal;
pub use sys::{BoxFuture, Sys};
pub use variables::Variables;
