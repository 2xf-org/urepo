//! Listening for requests on the loopback address.

use crate::http::{Request, Response};
use crate::sys::BoxFuture;

/// What answers each request that arrives. It is called once for each
/// request, on whichever thread polls the serving future, and its answer
/// goes back to the client whole.
///
/// The request's `url` is the target the client asked for, such as
/// `/state.json?from=1`, and its `body` is empty: a server never reads one.
pub type Handler = Box<dyn Fn(&Request) -> Response + Send + Sync>;

/// A listener that is bound and serves while its future is polled.
pub struct Serving<'sys> {
    /// The port that is bound, which is the one asked for unless that was 0.
    pub port: u16,
    /// Accepts and answers connections until it is dropped, which closes the
    /// listener. It never completes.
    pub until_dropped: BoxFuture<'sys, ()>,
}
