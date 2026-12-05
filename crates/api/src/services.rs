//! The Services extension point.

/// An extension that starts and stops what projects need on your machine.
pub trait Services: Send + Sync {
    /// The name that a project writes in `[project.<name>.services]`, such as
    /// `compose`.
    fn name(&self) -> &'static str;
}
