//! The contracts of the core frozen as golden files (`golden/`), each built
//! in the simulator over fixed fixtures: keys, the store's layout, the
//! outputs archive, the JSON of every view, what a release writes to
//! GitHub, the variables read, and every error's text and exit status.

mod errors;
mod github;
mod keys;
mod store;
mod variables;
mod views;
