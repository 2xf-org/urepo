//! The remote store: it answers, and a laptop is not set to write.

use urepo_core::check::{CheckName, CheckStatus, Strictness};
use urepo_sys::sim::Bucket;

use crate::support::check::{FakeConditions, ROOT_FILE, VERSION, check, find, world};
use crate::support::world;

const BUCKET: &str = "https://acme-store.s3.us-east-1.amazonaws.com";

fn with_remote(world: &mut urepo_sys::sim::World) {
    world::write(
        world,
        &[(
            ".urepo/urepo.toml",
            &format!("{ROOT_FILE}\n[store]\nremote = \"s3://acme-store\"\n"),
        )],
    );
}

fn with_key(world: &mut urepo_sys::sim::World) {
    world.set_variable("AWS_ACCESS_KEY_ID", "AKIDREAD");
    world.set_variable("AWS_SECRET_ACCESS_KEY", "secret");
}

#[test]
fn a_workspace_with_no_remote_has_no_store_check() {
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
            .all(|check| check.name != CheckName::Store)
    );
}

#[test]
fn a_bucket_that_answers_passes() {
    let mut world = world();
    with_remote(&mut world);
    with_key(&mut world);
    world.serve(
        format!("{BUCKET}/"),
        Bucket::new(BUCKET).allow_read("AKIDREAD", "trusted/"),
    );
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    assert_eq!(find(&view, CheckName::Store).status, CheckStatus::Passed);
}

#[test]
fn a_bucket_that_refuses_the_key_is_a_problem() {
    let mut world = world();
    with_remote(&mut world);
    with_key(&mut world);
    world.serve(format!("{BUCKET}/"), Bucket::new(BUCKET));
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let store = find(&view, CheckName::Store);
    assert_eq!(store.status, CheckStatus::Failed);
    assert!(
        store.problems[0].starts_with("s3://acme-store does not answer"),
        "{store:?}"
    );
}

#[test]
fn a_remote_without_a_key_is_not_checked() {
    let mut world = world();
    with_remote(&mut world);
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let store = find(&view, CheckName::Store);
    assert_eq!(store.status, CheckStatus::NotChecked);
    assert!(
        store.not_checked[0].contains("AWS_ACCESS_KEY_ID"),
        "{store:?}"
    );
}

#[test]
fn a_laptop_set_to_write_to_the_remote_store_is_a_problem() {
    let mut world = world();
    with_remote(&mut world);
    world.set_variable("UREPO_STORE_WRITE", "trusted");
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let store = find(&view, CheckName::Store);
    assert!(
        store.problems[0]
            .starts_with("UREPO_STORE_WRITE names `trusted` outside continuous integration"),
        "{store:?}"
    );
}

#[test]
fn a_prefix_that_is_neither_trusted_nor_a_pull_request_is_a_problem() {
    let mut world = world();
    with_remote(&mut world);
    world.set_variable("GITHUB_ACTIONS", "true");
    world.set_variable("UREPO_STORE_WRITE", "main");
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let store = find(&view, CheckName::Store);
    assert!(
        store.problems[0].starts_with("UREPO_STORE_WRITE is `main`, which is not valid"),
        "{store:?}"
    );
}
