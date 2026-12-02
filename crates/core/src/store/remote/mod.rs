//! The remote store: its address and prefixes, credentials, signed requests, listings, and the
//! objects of one prefix.

pub(super) mod credentials;
pub(super) mod list_page;
pub(super) mod remote;
pub(super) mod remote_address;
pub(super) mod remote_objects;
pub(super) mod remote_prefix;
pub(super) mod remote_status;
pub(super) mod signature;
