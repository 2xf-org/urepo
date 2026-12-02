//! With no token, the checks that need GitHub are not checked, and the
//! command's status depends on the strictness.

use urepo_core::check::{CheckName, CheckStatus, Strictness};

use crate::support::check::{CONDITIONS, FakeConditions, VERSION, check, status, world};

#[test]
fn without_a_token_every_condition_is_not_checked_and_the_status_is_zero() {
    let mut world = world();
    let view = check(
        &mut world,
        &FakeConditions::without_token(),
        VERSION,
        Strictness::Lenient,
    );
    for name in CONDITIONS.into_iter().chain([CheckName::UrepoApp]) {
        assert_eq!(status(&view, name), CheckStatus::NotChecked, "{name:?}");
    }
    assert_eq!(view.problems, 0);
    assert!(view.unchecked >= 4);
}

#[test]
fn without_a_token_the_strict_mode_fails_the_command() {
    let mut world = world();
    let view = check(
        &mut world,
        &FakeConditions::without_token(),
        VERSION,
        Strictness::Strict,
    );
    assert_eq!(view.problems, view.unchecked);
    assert!(view.problems > 0);
}
