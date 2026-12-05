//! The remote store: its address, credentials, signed requests, listings, and the objects
//! under `trusted`.

pub(super) mod credentials;
pub(super) mod list_page;
pub(super) mod remote;
pub(super) mod remote_address;
pub(super) mod remote_objects;
pub(super) mod remote_status;
pub(super) mod signature;
