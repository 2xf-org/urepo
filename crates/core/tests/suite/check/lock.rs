//! The tools against the catalog, and the lock against both: one test per
//! problem.

use urepo_core::check::{CheckName, CheckStatus, Strictness};

use crate::support::check::{FakeConditions, ROOT_FILE, check, find, lock_file, status, world};
use crate::support::world;

fn lock_problems(world: &mut urepo_sys::sim::World) -> Vec<String> {
    let view = check(world, &FakeConditions::compliant(), Strictness::Lenient);
    find(&view, CheckName::Lock).problems.clone()
}

#[test]
fn a_matching_lock_passes_the_tools_and_the_lock() {
    let mut world = world();
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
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
    let problems = lock_problems(&mut world);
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
    let problems = lock_problems(&mut world);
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
    let problems = lock_problems(&mut world);
    assert_eq!(problems.len(), 1);
    assert!(problems[0].starts_with(
        "uv 0.5.0 on linux-x86_64 is in .urepo/urepo.lock and no project resolves it"
    ));
}
