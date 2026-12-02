//! The platforms a task may run on in continuous integration, whose keys the
//! planner and the trusted lookups try.
//!
//! urepo cannot tell which platform a runner label means, so a task is
//! recorded, for `urepo ci jobs`, or tested, for the gate *checks*, when its key
//! for any supported platform whose lock pins every tool of its project has a
//! record. This assumes each task runs on one runner; a record from a
//! platform the task no longer runs on satisfies it until it expires.

use urepo_sys::Platform;

use crate::tool::Toolbox;

/// The tools of `home`, this machine's toolbox, for every supported
/// platform, this machine's first, so that its key is the one reported when
/// no platform has a record.
pub(crate) fn toolboxes(home: &Toolbox) -> Vec<Toolbox> {
    let mut toolboxes = vec![home.clone()];
    toolboxes.extend(
        Platform::ALL
            .into_iter()
            .filter(|platform| *platform != home.platform())
            .map(|platform| home.for_platform(platform)),
    );
    toolboxes
}
