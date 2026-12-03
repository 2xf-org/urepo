//! A session of the workspace at the root with no extension, for the
//! checks of the configuration.

use std::path::Path;
use std::sync::LazyLock;

use urepo_core::config::Configuration;
use urepo_core::extension::{Extension, ExtensionCatalog};
use urepo_core::model::ExtensionName;
use urepo_core::session::{Outside, Session};
use urepo_ext::Compose;
use urepo_sys::Sys;

use super::questions::ROOT;

/// The program that runs stacks, which no test here starts.
static STACKS: LazyLock<Compose> = LazyLock::new(Compose::new);

fn no_built_in(_: &Path) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

fn no_available(_: &Configuration) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

/// A session of the workspace at the root with no extension available, and
/// `built_in_names` as the names of the built-in ones.
pub(crate) fn session_with<'call>(
    sys: &'call dyn Sys,
    built_in_names: &'call [ExtensionName],
) -> Session<'call> {
    let catalog = ExtensionCatalog {
        built_in_names,
        built_in: &no_built_in,
        available: &no_available,
    };
    let outside = Outside { stacks: &*STACKS };
    Session::open(sys, Path::new(ROOT), catalog, outside)
}
