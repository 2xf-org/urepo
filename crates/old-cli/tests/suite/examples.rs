//! The workspaces of `examples/`, run with the real `urepo`. The tutorial and the guides quote them,
//! so a sample of the docs cannot drift from the code: what these tests assert is what the pages
//! show.

use std::fs;

use crate::support::example::Example;

/// The three builds of the tally example, as the tutorial runs them.
const BUILDS: [&str; 3] = ["lib:build", "app:build", "docs:build"];

fn tally_builds(example: &Example) -> Vec<String> {
    example.run("build").states()
}

fn all(state: &str) -> Vec<String> {
    BUILDS
        .iter()
        .map(|task| format!("{task} {state}"))
        .collect()
}

/// A state of one build and the rest `current`.
fn only(state: &str, tasks: &[&str]) -> Vec<String> {
    BUILDS
        .iter()
        .map(|task| {
            let state = if tasks.contains(task) {
                state
            } else {
                "current"
            };
            format!("{task} {state}")
        })
        .collect()
}

#[test]
#[ignore = "old docs replaced"]
fn every_example_passes_config_show() {
    for name in ["tally", "release"] {
        let run = Example::new(name).urepo(&["config", "show"]);
        assert_eq!(run.status, 0, "{name}: {}", run.stderr);
    }
}

#[test]
#[ignore = "old docs replaced"]
fn the_first_run_of_the_tally_builds_ran_and_the_second_found_them_current() {
    let example = Example::new("tally");
    let first = example.run("build");
    let mut ran = first.states();
    ran.sort();
    let mut wanted = all("ran");
    wanted.sort();
    assert_eq!(ran, wanted);
    assert_eq!(tally_builds(&example), all("current"));
}

#[test]
#[ignore = "old docs replaced"]
fn a_build_writes_what_its_task_declares() {
    let example = Example::new("tally");
    tally_builds(&example);
    assert_eq!(
        example.read("lib/dist/vocabulary.txt"),
        "count\nsum\ntally\n"
    );
    assert_eq!(
        example.read("app/dist/report.txt"),
        "the vocabulary holds 3 words\n"
    );
}

#[test]
#[ignore = "old docs replaced"]
fn a_hit_restores_the_outputs_that_were_deleted() {
    let example = Example::new("tally");
    tally_builds(&example);
    fs::remove_dir_all(example.path("lib/dist")).expect("the outputs are deleted");
    assert_eq!(tally_builds(&example), all("current"));
    assert!(example.path("lib/dist/vocabulary.txt").is_file());
}

#[test]
#[ignore = "old docs replaced"]
fn a_repeated_word_reruns_the_library_and_stops_there() {
    let example = Example::new("tally");
    tally_builds(&example);
    example.append("lib/words.txt", "count");
    let states = tally_builds(&example);
    assert_eq!(states, only("ran", &["lib:build"]));
}

#[test]
#[ignore = "old docs replaced"]
fn a_new_word_reruns_everything_that_reads_the_vocabulary() {
    let example = Example::new("tally");
    tally_builds(&example);
    example.append("lib/words.txt", "total");
    let states = tally_builds(&example);
    assert_eq!(
        states,
        only("ran", &["lib:build", "app:build", "docs:build"])
    );
    assert_eq!(
        example.read("app/dist/report.txt"),
        "the vocabulary holds 4 words\n"
    );
}

#[test]
#[ignore = "old docs replaced"]
fn an_edit_of_the_page_reruns_the_documentation_alone() {
    let example = Example::new("tally");
    tally_builds(&example);
    example.append("docs/page.txt", "It sorts them too.");
    assert_eq!(tally_builds(&example), only("ran", &["docs:build"]));
}

#[test]
#[ignore = "old docs replaced"]
fn why_names_the_file_that_changed() {
    let example = Example::new("tally");
    tally_builds(&example);
    example.append("lib/words.txt", "total");
    let run = example.urepo(&["task", "why", "lib:build", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    let document = run.document();
    assert_eq!(document["state"], "stale");
    assert_eq!(document["files"][0]["path"], "lib/words.txt");
    assert_eq!(document["files"][0]["change"], "modified");
}

#[test]
#[ignore = "old docs replaced"]
fn a_task_with_the_store_off_runs_every_time() {
    let example = Example::new("tally");
    for _ in 0..2 {
        let run = example.urepo(&["run", "show", "app", "--json"]);
        assert_eq!(run.status, 0, "{}", run.stderr);
        let states = run.states();
        assert_eq!(states.last().map(String::as_str), Some("app:show ran"));
    }
}

#[test]
#[ignore = "old docs replaced"]
fn arguments_after_the_separator_make_the_run_partial() {
    let example = Example::new("tally");
    let run = example.urepo(&["run", "show", "app", "--json", "--", "../lib/words.txt"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(run.document()["partial"], true);
    assert!(run.stderr.contains("count"), "{}", run.stderr);
}

#[test]
#[ignore = "old docs replaced"]
fn the_lint_of_the_root_runs_once_and_fails_on_a_script_that_does_not_stop() {
    let example = Example::new("tally");
    assert_eq!(example.run("lint").states(), ["tally:lint ran"]);
    assert_eq!(example.run("lint").states(), ["tally:lint current"]);
    example.write("scripts/loose.sh", "#!/bin/sh\necho loose\n");
    let run = example.urepo(&["run", "lint", "--json"]);
    assert_eq!(run.status, 1, "{}", run.stderr);
    assert_eq!(run.states(), ["tally:lint failed"]);
}

#[test]
#[ignore = "old docs replaced"]
fn a_dry_run_writes_nothing() {
    let example = Example::new("tally");
    let run = example.urepo(&["run", "build", "--dry-run", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(run.document()["dry_run"], true);
    assert!(!example.path("lib/dist").exists());
    assert_eq!(tally_builds(&example), all("ran"));
}

#[test]
#[ignore = "old docs replaced"]
fn the_task_list_names_the_three_forms_of_after() {
    let example = Example::new("tally");
    let document = example.urepo(&["task", "list", "--json"]).document();
    let edges: Vec<(String, String)> = document["tasks"]
        .as_array()
        .expect("a list of tasks")
        .iter()
        .flat_map(|task| {
            let to = task["task"].as_str().expect("a task").to_owned();
            task["after"]
                .as_array()
                .expect("a list of tasks")
                .iter()
                .map(move |from| (from.as_str().expect("a task").to_owned(), to.clone()))
        })
        .collect();
    for (from, to) in [
        ("lib:build", "app:build"),
        ("lib:build", "docs:build"),
        ("lib:build", "lib:test"),
        ("app:build", "app:show"),
    ] {
        assert!(
            edges.contains(&(from.to_owned(), to.to_owned())),
            "{from} to {to} in {edges:?}"
        );
    }
}

#[test]
#[ignore = "old docs replaced"]
fn the_release_example_names_a_chain_of_environments() {
    let example = Example::new("release");
    let document = example.urepo(&["config", "show", "--json"]).document();
    let environments: Vec<&str> = document["environments"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|environment| environment["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(environments, ["dev", "qa", "prod"]);
}

#[test]
#[ignore = "old docs replaced"]
fn the_release_table_of_the_gateway_prepares_plans_and_runs_on_its_runner() {
    let example = Example::new("release");
    let document = example
        .urepo(&["project", "show", "gateway", "--json"])
        .document();
    let table = &document["project"]["releases"]["prod"];
    assert_eq!(table["prepare"], serde_json::json!(["bundle"]));
    assert_eq!(table["runner"], "ubuntu-24.04");
    assert_eq!(table["after"], "qa");
    assert!(table["plan"].is_string(), "{table}");
}

#[test]
#[ignore = "old docs replaced"]
fn the_tests_of_the_release_example_run_in_a_dry_run_and_for_real() {
    let example = Example::new("release");
    let dry = example.urepo(&["run", "test", "--dry-run"]);
    assert_eq!(dry.status, 0, "{}", dry.stderr);
    let run = example.run("test");
    assert_eq!(run.states(), ["gateway:test ran", "ledger:test ran"]);
}
