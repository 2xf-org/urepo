//! `urepo ui`: the same document as the full-screen view, read only, to a
//! browser on this machine.

mod arguments;
mod respond;
mod serve;

pub(crate) use arguments::Arguments;
pub(crate) use respond::respond;
pub(crate) use serve::run;
