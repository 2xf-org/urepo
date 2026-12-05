//! Keys: the key document of a task joined from the graph, the tools and the extensions, the
//! keys of tasks in continuous integration computed without running, and the last key kept for
//! `urepo task why`.

pub(super) mod ci_keys;
pub(super) mod keying;
pub(super) mod last_key;
