//! Sessions over the simulated world's workspace at `ROOT`.

use std::path::Path;
use std::sync::LazyLock;

use urepo_core::config::Configuration;
use urepo_core::extension::{Extension, ExtensionCatalog};
use urepo_core::session::{Outside, Session};
use urepo_sys::Sys;

use super::stack::FakeDriver;
use super::world::ROOT;

/// The stack driver of a session that starts no stack.
static DRIVER: LazyLock<FakeDriver> = LazyLock::new(FakeDriver::default);

fn no_built_in(_: &Path) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

fn no_available(_: &Configuration) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

/// A catalog with no extension.
pub(crate) fn no_extensions() -> ExtensionCatalog<'static> {
    ExtensionCatalog {
        built_in_names: &[],
        built_in: &no_built_in,
        available: &no_available,
    }
}

/// The outside of a session that starts no stack.
pub(crate) fn outside() -> Outside<'static> {
    Outside { stacks: &*DRIVER }
}

/// A session of the workspace at `ROOT` with no extension.
pub(crate) fn empty(sys: &dyn Sys) -> Session<'_> {
    Session::open(sys, Path::new(ROOT), no_extensions(), outside())
}

/// A session of the workspace that holds `folder`, with no extension.
pub(crate) fn at<'call>(sys: &'call dyn Sys, folder: &Path) -> Session<'call> {
    Session::open(sys, folder, no_extensions(), outside())
}
