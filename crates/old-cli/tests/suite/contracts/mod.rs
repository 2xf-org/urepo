//! The contracts of the `urepo` command, frozen as golden files: the help of
//! every group, the text and JSON of the views over a copy of
//! `examples/tally`, and the refusals with their exit statuses. Each golden
//! holds one invocation of the built `urepo`, normalized by `support/normalize.rs`.

mod help;
mod refusals;
mod runs;
mod views;
