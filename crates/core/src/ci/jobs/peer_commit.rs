//! The variable a contract's `check` task reads the peer's live commit from.

use urepo_sys::{Overlay, Sys};

use crate::model::{Commit, Contract};

/// `sys` with `UREPO_PEER_COMMIT` set to `peer`: a task that passes it gets a
/// key, and a run, for that peer.
pub(crate) fn with_peer<'sys>(sys: &'sys dyn Sys, peer: &Commit) -> Overlay<'sys> {
    Overlay::new(sys).with_variable(Contract::PEER_COMMIT, peer.to_string())
}
