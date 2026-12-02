//! The tools against the catalog, and the lock against both: one test per
//! problem.

use urepo_core::check::{CheckName, CheckStatus, Strictness};

use crate::support::check::{
    FakeConditions, ROOT_FILE, VERSION, check, find, lock_file, status, world,
};
use crate::support::world;

fn lock_problems(world: &mut urepo_sys::sim::World, running: &str) -> Vec<String> {
    let view = check(
        world,
        &FakeConditions::compliant(),
        running,
        Strictness::Lenient,
    );
    find(&view, CheckName::Lock).problems.clone()
}

#[test]
fn a_matching_lock_passes_the_tools_and_the_lock() {
    let mut world = world();
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    assert_eq!(status(&view, CheckName::Tools), CheckStatus::Passed);
    assert_eq!(status(&view, CheckName::Lock), CheckStatus::Passed);
}

#[test]
fn a_tool_the_catalog_does_not_have_is_a_problem_of_the_tools() {
    let mut world = world();
    world::write(
        &mut world,
        &[(
            ".urepo/urepo.toml",
            &ROOT_FILE.replace("uv = \"0.6.0\"", "uv = \"0.6.0\"\nruby = \"3.4.0\""),
        )],
    );
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let tools = find(&view, CheckName::Tools);
    assert_eq!(tools.status, CheckStatus::Failed);
    assert!(
        tools.problems[0].starts_with("ruby 3.4.0 on linux-x86_64: the catalog has no tool `ruby`"),
        "{tools:?}"
    );
}

#[test]
fn a_tool_a_project_overrides_is_checked_too() {
    let mut world = world();
    world::write(
        &mut world,
        &[(
            "hub/urepo.toml",
            "[project]\nname = \"hub\"\n\n[tools]\npython = \"3.99.0\"\n",
        )],
    );
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    assert!(find(&view, CheckName::Tools).problems[0].starts_with("python 3.99.0"));
}

#[test]
fn a_tool_that_is_not_locked_says_to_install() {
    let mut world = world();
    let mut lock = lock_file();
    lock.archives.clear();
    world::write(&mut world, &[(".urepo/urepo.lock", &lock.to_toml())]);
    let problems = lock_problems(&mut world, VERSION);
    assert_eq!(
        problems,
        ["uv 0.6.0 is not in .urepo/urepo.lock for linux-x86_64; run `urepo tool install`"]
    );
}

#[test]
fn a_locked_archive_at_another_address_than_the_catalogs_is_reported() {
    let mut world = world();
    let mut lock = lock_file();
    lock.archives[0].url = "https://example.test/uv.tar.gz".to_owned();
    world::write(&mut world, &[(".urepo/urepo.lock", &lock.to_toml())]);
    let problems = lock_problems(&mut world, VERSION);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].contains("addresses https://example.test/uv.tar.gz and the catalog addresses https://github.com/astral-sh/uv"));
}

#[test]
fn an_entry_that_no_project_resolves_is_stale() {
    let mut world = world();
    let mut lock = lock_file();
    let mut old = lock.archives[0].clone();
    old.version = "0.5.0".parse().expect("a version");
    lock.archives.push(old);
    world::write(&mut world, &[(".urepo/urepo.lock", &lock.to_toml())]);
    let problems = lock_problems(&mut world, VERSION);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with(
        "uv 0.5.0 on linux-x86_64 is in .urepo/urepo.lock and no project resolves it"
    ));
}

/// A world whose workspace root holds the `urepo` script, which reads the pin.
fn with_script() -> urepo_sys::sim::World {
    let mut world = world();
    world::write(&mut world, &[("urepo", "#!/bin/sh\n")]);
    world
}

#[test]
fn a_lock_without_the_urepo_pin_says_to_install_when_the_script_reads_it() {
    let mut world = with_script();
    let mut lock = lock_file();
    lock.urepo = None;
    world::write(&mut world, &[(".urepo/urepo.lock", &lock.to_toml())]);
    let problems = lock_problems(&mut world, VERSION);
    assert_eq!(
        problems,
        [
            ".urepo/urepo.lock does not pin urepo 0.1.0, and the `urepo` script reads the pin; run `urepo tool install`"
        ]
    );
}

#[test]
fn a_lock_without_the_urepo_pin_is_a_note_without_the_script() {
    let mut world = world();
    let mut lock = lock_file();
    lock.urepo = None;
    world::write(&mut world, &[(".urepo/urepo.lock", &lock.to_toml())]);
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let check = find(&view, CheckName::Lock);
    assert_eq!(check.status, CheckStatus::Passed);
    assert_eq!(
        check.notes,
        [
            ".urepo/urepo.lock does not pin urepo 0.1.0; nothing reads the pin, since the workspace root has no `urepo` script"
        ]
    );
}

#[test]
fn a_lock_that_pins_another_urepo_than_the_root_file_is_reported() {
    let mut world = with_script();
    let mut lock = lock_file();
    lock.urepo.as_mut().expect("a pin").version = "0.0.9".parse().expect("a version");
    world::write(&mut world, &[(".urepo/urepo.lock", &lock.to_toml())]);
    let problems = lock_problems(&mut world, VERSION);
    assert_eq!(
        problems,
        [
            ".urepo/urepo.lock pins urepo 0.0.9 and .urepo/urepo.toml names 0.1.0, and the `urepo` script reads the pin; run `urepo tool install`"
        ]
    );
}

#[test]
fn a_lock_with_no_checksum_for_this_platform_is_reported() {
    let mut world = with_script();
    let mut lock = lock_file();
    lock.urepo.as_mut().expect("a pin").checksums.clear();
    world::write(&mut world, &[(".urepo/urepo.lock", &lock.to_toml())]);
    let problems = lock_problems(&mut world, VERSION);
    assert_eq!(
        problems,
        [
            ".urepo/urepo.lock has no checksum of urepo 0.1.0 for linux-x86_64, and the `urepo` script reads the pin; run `urepo tool install`"
        ]
    );
}

#[test]
fn a_running_urepo_that_is_not_the_pinned_one_says_to_use_the_script() {
    let mut world = world();
    let problems = lock_problems(&mut world, "0.2.0");
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with(
        "this urepo is 0.2.0 and .urepo/urepo.toml pins 0.1.0; run urepo through the `urepo` script"
    ));
}
