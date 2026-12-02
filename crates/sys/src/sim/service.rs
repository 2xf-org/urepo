//! A simulated network service.

use std::any::Any;

use crate::clock::Timestamp;
use crate::http::{Request, Response};

/// Something that answers the requests sent to its URL prefix in a simulated
/// world.
///
/// It keeps its own state, which lives in the world across runs, so a model
/// of a bucket or of an API stays as the last run left it. A test reads that
/// state back with [`World::service_mut`](crate::sim::World::service_mut).
/// A closure `FnMut(&Request, Timestamp) -> Response` is a service too.
pub trait Service: Any + Send {
    /// Answers `request`, which arrives when the wall clock reads `at`.
    fn answer(&mut self, request: &Request, at: Timestamp) -> Response;
}

impl<F> Service for F
where
    F: FnMut(&Request, Timestamp) -> Response + Send + 'static,
{
    fn answer(&mut self, request: &Request, at: Timestamp) -> Response {
        self(request, at)
    }
}
