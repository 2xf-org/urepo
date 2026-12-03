//! The graph is a check, not a crash.

use urepo_core::check::{CheckName, CheckStatus};

use crate::support::check::{VERSION, check, find, status, world};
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
    let view = check(&mut world, VERSION);
    let graph = find(&view, CheckName::Graph);
    assert_eq!(graph.status, CheckStatus::Failed);
    assert!(graph.problems[0].contains("nothing"), "{graph:?}");
    assert_eq!(status(&view, CheckName::Lock), CheckStatus::Passed);
    assert!(view.problems >= 1);
}

#[test]
fn a_project_file_with_problems_leaves_the_graph_to_say_the_files_are_why() {
    let mut world = world();
    world::write(
        &mut world,
        &[("hub/urepo.toml", "[project]\nnmae = \"hub\"\n")],
    );
    let view = check(&mut world, VERSION);
    assert!(view.files.iter().any(|file| !file.problems.is_empty()));
    let graph = find(&view, CheckName::Graph);
    assert!(
        graph.problems[0].contains("listed under the files"),
        "{graph:?}"
    );
}

#[test]
fn a_root_file_that_does_not_read_runs_no_other_check() {
    let mut world = world();
    world::write(
        &mut world,
        &[(
            ".urepo/urepo.toml",
            "[workspace]\nname = \"x\"\nfstrcut = \"1\"\n",
        )],
    );
    let view = check(&mut world, VERSION);
    assert!(view.checks.is_empty());
    assert!(view.problems >= 1);
}
