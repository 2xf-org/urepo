//! A workspace opened once: the configuration, the registry of its extensions, the
//! graph, the tools of this machine, the store, the scheduler and the stacks, each built the
//! first time a command asks, and the capabilities beyond the files the folders below releases
//! need. The commands of `release`, `ci`, `check`, `init` and `import` take a [`Session`]; the
//! folders below it take the pieces.

mod outside;
mod session;

// The loading chain, and what it holds of the world.
pub use outside::Outside;
pub use session::Session;
