//! What the full-screen view shows: one document, built from the core's
//! views.

mod document;
#[cfg(test)]
pub(crate) mod fixture;
mod load;
mod pane;
mod recorder;
mod task_row;

pub(crate) use document::{Document, ReleasePane, RunState};
pub(crate) use load::{release, states};
pub(crate) use pane::Pane;
pub(crate) use recorder::Recorder;
pub(crate) use task_row::TaskRow;
