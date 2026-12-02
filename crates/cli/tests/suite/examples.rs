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
fn every_example_passes_config_show() {
    for name in ["tally", "release"] {
        let run = Example::new(name).urepo(&["config", "show"]);
        assert_eq!(run.status, 0, "{name}: {}", run.stderr);
    }
}

#[test]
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
fn a_hit_restores_the_outputs_that_were_deleted() {
    let example = Example::new("tally");
    tally_builds(&example);
    fs::remove_dir_all(example.path("lib/dist")).expect("the outputs are deleted");
    assert_eq!(tally_builds(&example), all("current"));
    assert!(example.path("lib/dist/vocabulary.txt").is_file());
}

#[test]
fn a_repeated_word_reruns_the_library_and_stops_there() {
    let example = Example::new("tally");
    tally_builds(&example);
    example.append("lib/words.txt", "count");
    let states = tally_builds(&example);
    assert_eq!(states, only("ran", &["lib:build"]));
}

#[test]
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
fn an_edit_of_the_page_reruns_the_documentation_alone() {
    let example = Example::new("tally");
    tally_builds(&example);
    example.append("docs/page.txt", "It sorts them too.");
    assert_eq!(tally_builds(&example), only("ran", &["docs:build"]));
}

#[test]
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
fn arguments_after_the_separator_make_the_run_partial() {
    let example = Example::new("tally");
    let run = example.urepo(&["run", "show", "app", "--json", "--", "../lib/words.txt"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(run.document()["partial"], true);
    assert!(run.stderr.contains("count"), "{}", run.stderr);
}

#[test]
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
fn a_dry_run_writes_nothing() {
    let example = Example::new("tally");
    let run = example.urepo(&["--dry-run", "run", "build", "--json"]);
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert_eq!(run.document()["dry_run"], true);
    assert!(!example.path("lib/dist").exists());
    assert_eq!(tally_builds(&example), all("ran"));
}

#[test]
fn the_graph_draws_the_three_forms_of_after() {
    let example = Example::new("tally");
    let document = example.urepo(&["task", "graph", "--json"]).document();
    let edges: Vec<(String, String)> = document["edges"]
        .as_array()
        .expect("a list of edges")
        .iter()
        .map(|edge| {
            (
                edge["from"].as_str().expect("a task").to_owned(),
                edge["to"].as_str().expect("a task").to_owned(),
            )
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
fn the_release_example_names_a_chain_of_environments_and_a_contract() {
    let example = Example::new("release");
    let document = example.urepo(&["config", "show", "--json"]).document();
    let environments: Vec<&str> = document["workspace"]["environments"]
        .as_array()
        .expect("a list")
        .iter()
        .map(|environment| environment["name"].as_str().expect("a name"))
        .collect();
    assert_eq!(environments, ["dev", "qa", "prod"]);
    let contract = &document["workspace"]["contracts"]["ledger-gateway"];
    assert_eq!(contract["binds"], serde_json::json!(["ledger", "gateway"]));
    assert_eq!(contract["check"], "ledger:compatibility");
}

#[test]
fn the_release_table_of_the_gateway_has_instances_waves_a_window_and_brackets() {
    let example = Example::new("release");
    let document = example
        .urepo(&["project", "show", "gateway", "--json"])
        .document();
    let table = &document["project"]["releases"]["prod"];
    assert_eq!(table["instances"]["file"], "instances.json");
    assert_eq!(
        table["rollout"][0]["instances"],
        serde_json::json!(["pilot"])
    );
    assert_eq!(
        table["before"],
        serde_json::json!(["ledger:pause-gateways"])
    );
    assert_eq!(
        table["finally"],
        serde_json::json!(["ledger:resume-gateways"])
    );
    assert_eq!(table["gates"]["window"]["zone"], "America/New_York");
    assert_eq!(table["gates"]["approvals"], 2);
}

#[test]
fn the_release_example_holds_one_release_file() {
    let example = Example::new("release");
    let document = example.urepo(&["config", "show", "--json"]).document();
    assert_eq!(
        document["releases"].as_array().map(Vec::len),
        Some(1),
        "{document}"
    );
}

#[test]
fn the_tests_of_the_release_example_run_in_a_dry_run_and_for_real() {
    let example = Example::new("release");
    let dry = example.urepo(&["--dry-run", "run", "test"]);
    assert_eq!(dry.status, 0, "{}", dry.stderr);
    let run = example.run("test");
    assert_eq!(run.states(), ["gateway:test ran", "ledger:test ran"]);
}

#[test]
fn the_check_of_the_contract_sees_the_peer_commit_it_is_given() {
    let example = Example::new("release");
    let run = example.urepo_with(
        &["run", "compatibility", "ledger"],
        &[("UREPO_PEER_COMMIT", "7c1e0d4a9b1f")],
    );
    assert_eq!(run.status, 0, "{}", run.stderr);
    assert!(
        run.stderr.contains("the gateway at 7c1e0d4a9b1f"),
        "{}",
        run.stderr
    );
}
