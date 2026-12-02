//! `urepo config check` beyond the files (W16, §9): the graph, the tools and the
//! lock, the store, the images, and the three conditions with the urepo app,
//! against a deterministic fake of GitHub's answers.

mod conditions;
mod graph;
mod images;
mod lock;
mod store;
mod strictness;
