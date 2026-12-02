//! The images check: a project that declares no image is not checked, so a
//! workspace without images has no images check.

use urepo_core::check::{CheckName, Strictness};

use crate::support::check::{FakeConditions, VERSION, check, world};

#[test]
fn a_workspace_without_images_has_no_images_check() {
    let mut world = world();
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    assert!(
        view.checks
            .iter()
            .all(|check| check.name != CheckName::Images)
    );
}
