//! Sessions over a simulated workspace, with no extension.

use std::path::Path;
use std::sync::LazyLock;

use urepo_core::config::Configuration;
use urepo_core::extension::{Extension, ExtensionCatalog};
use urepo_core::session::{Outside, Session};
use urepo_ext::Compose;
use urepo_sys::Sys;

/// The program that runs stacks, which an import never starts.
static STACKS: LazyLock<Compose> = LazyLock::new(Compose::new);

fn no_built_in(_: &Path) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

fn no_available(_: &Configuration) -> Vec<Box<dyn Extension>> {
    Vec::new()
}

/// A session of the workspace that holds `folder`, with no extension.
pub(crate) fn at<'call>(sys: &'call dyn Sys, folder: &Path) -> Session<'call> {
    let catalog = ExtensionCatalog {
        built_in_names: &[],
        built_in: &no_built_in,
        available: &no_available,
    };
    Session::open(sys, folder, catalog, Outside { stacks: &*STACKS })
}
