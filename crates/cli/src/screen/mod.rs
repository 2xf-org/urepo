//! The full-screen view: three panes over the document, drawn on the
//! terminal, and the keys that start runs.

pub(crate) mod draw;
mod keys;
mod session;
mod terminal_keys;

pub(crate) use session::run;

#[cfg(test)]
pub(crate) use keys::{Key, State};
#[cfg(test)]
pub(crate) use session::follow;
