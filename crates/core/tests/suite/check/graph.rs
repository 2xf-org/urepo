//! The graph is a check, not a crash.

use urepo_core::check::{CheckName, CheckStatus, Strictness};

use crate::support::check::{self, FakeConditions, VERSION, check, find, status, world};
use crate::support::world;

#[test]
fn a_task_that_waits_for_nothing_is_a_problem_of_the_graph_and_the_other_checks_still_run() {
    let mut world = world();
    world::write(
        &mut world,
        &[(
            "hub/urepo.toml",
            "[project]\nname = \"hub\"\n\n[task.test]\nrun = \"t\"\nafter = [\"nothing\"]\n",
        )],
    );
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let graph = find(&view, CheckName::Graph);
    assert_eq!(graph.status, CheckStatus::Failed);
    assert!(graph.problems[0].contains("nothing"), "{graph:?}");
    assert_eq!(status(&view, CheckName::Lock), CheckStatus::Passed);
    assert_eq!(status(&view, CheckName::UrepoApp), CheckStatus::Passed);
    assert!(view.problems >= 1);
}

#[test]
fn a_project_file_with_problems_leaves_the_graph_to_say_the_files_are_why() {
    let mut world = world();
    world::write(
        &mut world,
        &[("hub/urepo.toml", "[project]\nnmae = \"hub\"\n")],
    );
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    assert!(view.files.iter().any(|file| !file.problems.is_empty()));
    let graph = find(&view, CheckName::Graph);
    assert!(
        graph.problems[0].contains("listed under the files"),
        "{graph:?}"
    );
}

#[test]
fn a_root_file_that_does_not_read_leaves_one_item_not_checked() {
    let mut world = world();
    world::write(
        &mut world,
        &[(
            ".urepo/urepo.toml",
            "[workspace]\nname = \"x\"\nfstrcut = \"1\"\n",
        )],
    );
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    assert_eq!(view.checks.len(), 1);
    assert_eq!(view.checks[0].status, CheckStatus::NotChecked);
    assert!(view.problems >= 1);
}

/// The workspace of the checks with a contract between `hub` and `web`,
/// checked by `hub:compat`, whose `pass` list is `pass`.
fn contract_world(pass: &str) -> urepo_sys::sim::World {
    let mut world = world();
    let root = format!(
        "{}\n[contract.api]\npaths = [\"api/schema.json\"]\nbinds = [\"hub\", \"web\"]\ncheck = \"hub:compat\"\n",
        check::ROOT_FILE
    );
    world::write(&mut world, &[(".urepo/urepo.toml", &root)]);
    world::write(
        &mut world,
        &[(
            "hub/urepo.toml",
            &format!(
                "{}\n[task.compat]\nrun = \"compat\"\npass = [{pass}]\n",
                check::PROJECT_FILE
            ),
        )],
    );
    world::write(
        &mut world,
        &[(
            "web/urepo.toml",
            "[project]\nname = \"web\"\n\n[task.build]\nrun = \"build\"\n",
        )],
    );
    world::write(&mut world, &[("api/schema.json", "{}\n")]);
    world
}

#[test]
fn a_contract_check_that_does_not_pass_the_peer_commit_is_a_problem_of_the_graph() {
    let mut world = contract_world("");
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let graph = find(&view, CheckName::Graph);
    assert_eq!(graph.status, CheckStatus::Failed, "{graph:?}");
    assert!(
        graph.problems[0].contains("does not name UREPO_PEER_COMMIT in `pass`"),
        "{graph:?}"
    );
}

#[test]
fn a_contract_check_that_passes_the_peer_commit_gets_a_note_about_ordinary_jobs() {
    let mut world = contract_world("\"UREPO_PEER_COMMIT\"");
    let view = check(
        &mut world,
        &FakeConditions::compliant(),
        VERSION,
        Strictness::Lenient,
    );
    let graph = find(&view, CheckName::Graph);
    assert_eq!(graph.status, CheckStatus::Passed, "{graph:?}");
    assert_eq!(
        graph.notes,
        [
            "the check hub:compat of contract `api` also runs in ordinary jobs with UREPO_PEER_COMMIT \
          empty, and must succeed there"
        ]
    );
}
