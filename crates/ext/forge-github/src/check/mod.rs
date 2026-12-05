//! The checks: the check workflow, and the marks that its runs on `main`
//! leave.

mod marks;
mod workflow;

pub(crate) use marks::read as marks;
pub(crate) use workflow::{file, fill};
