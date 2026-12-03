//! The check workflow (W11, §12): `urepo ci jobs`, `urepo ci run` and
//! `urepo ci result` on machines that share one bucket.

use urepo_core::ci::CheckFailure;
use urepo_core::run::{RunOutcome, TaskState};
use urepo_core::{ExitStatus, Fault};
use urepo_sys::sim::World;

use crate::support::workflow::{self, Branch, FakeComments, OUTPUT};
use crate::support::world;
use crate::support::{cloud, store};

/// A pull request machine whose bucket holds what the main branch recorded
/// for the `cloud` workspace as it is, with `changes` made to its files.
fn pull_request_after_main(seed: u64, changes: &[(&str, &str)]) -> World {
    let mut main = workflow::machine(seed, Branch::Main);
    workflow::run_every_job(&mut main);
    let mut pull_request = workflow::machine(seed + 1000, Branch::PullRequest);
    store::carry(&mut main, &mut pull_request);
    world::write(&mut pull_request, changes);
    pull_request
}

fn ids(view: &urepo_core::ci::CiJobsView) -> Vec<&str> {
    view.jobs.iter().map(|job| job.id.as_str()).collect()
}

/// W11's acceptance, first half.
#[test]
fn a_pull_request_that_changes_one_project_starts_jobs_for_that_project_only() {
    let mut world = pull_request_after_main(1, &[("apps/portal/page.txt", "page two\n")]);
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert_eq!(ids(&view), ["portal+ubuntu-latest"]);
    assert_eq!(
        view.jobs[0]
            .stale
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["portal:build", "portal:test"]
    );
}

/// W11's acceptance, second half: nothing stale, an empty matrix, and a
/// result that passes and says so on the pull request.
#[test]
fn the_required_check_reports_when_nothing_was_stale() {
    let mut world = pull_request_after_main(2, &[]);
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert!(view.jobs.is_empty());
    let output = world.files().read(OUTPUT).map(<[u8]>::to_vec);
    assert_eq!(output.as_deref(), Some(&b"jobs=[]\n"[..]));
    let comments = FakeComments::default();
    let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    assert_eq!(result.outcome, RunOutcome::Succeeded);
    assert!(result.failures.is_empty(), "{:?}", result.failures);
    assert!(result.ran.is_empty());
    assert_eq!(result.current, 7);
    let kept = comments.kept();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].pull_request, 7);
    assert!(
        kept[0]
            .body
            .starts_with("No task ran; 7 tasks were current.\n"),
        "{}",
        kept[0].body
    );
    assert!(
        kept[0].body.contains("| prod | none | `hub`, `portal` |"),
        "{}",
        kept[0].body
    );
}

#[test]
fn the_matrix_and_the_github_output_line_are_exact() {
    let mut world = workflow::machine(3, Branch::PullRequest);
    world.files_mut().write(OUTPUT, "earlier=1\n");
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert_eq!(
        ids(&view),
        [
            "core+ubuntu-latest",
            "hub+linux-8cpu",
            "hub+ubuntu-latest",
            "portal+ubuntu-latest"
        ]
    );
    let output = String::from_utf8(world.files().read(OUTPUT).expect("written").to_vec())
        .expect("the output is text");
    assert_eq!(
        output,
        concat!(
            "earlier=1\n",
            r#"jobs=[{"id":"core+ubuntu-latest","runner":"ubuntu-latest"},"#,
            r#"{"id":"hub+linux-8cpu","runner":"linux-8cpu"},"#,
            r#"{"id":"hub+ubuntu-latest","runner":"ubuntu-latest"},"#,
            r#"{"id":"portal+ubuntu-latest","runner":"ubuntu-latest"}]"#,
            "\n"
        )
    );
}

/// A job resolves again: what another machine recorded under the pull
/// request's prefix is current, and only the rest runs.
#[test]
fn a_job_runs_only_what_another_job_left_stale() {
    let mut first = workflow::machine(4, Branch::PullRequest);
    world::finished(first.run(async |sys| workflow::run(sys, "core+ubuntu-latest").await));
    let mut second = workflow::machine(5, Branch::PullRequest);
    store::carry(&mut first, &mut second);
    let view =
        world::finished(second.run(async |sys| workflow::run(sys, "hub+ubuntu-latest").await));
    let states: Vec<(String, TaskState)> = view
        .run
        .tasks
        .iter()
        .map(|report| (report.task.to_string(), report.state))
        .collect();
    assert_eq!(
        states,
        [
            ("core:build".to_owned(), TaskState::Current),
            ("hub:build".to_owned(), TaskState::Ran),
            ("hub:test".to_owned(), TaskState::Ran),
        ]
    );
}

#[test]
fn a_failed_task_exits_one_and_the_comment_lists_it() {
    let mut world = workflow::machine(6, Branch::PullRequest);
    world::write(&mut world, &[("apps/hub/fail.txt", "yes\n")]);
    workflow::run_every_job(&mut world);
    let comments = FakeComments::default();
    let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    assert_eq!(result.outcome, RunOutcome::Failed);
    assert_eq!(
        result.failures,
        [CheckFailure::Task {
            task: "hub:test".parse().expect("an address"),
            state: TaskState::Failed,
            job: "hub+ubuntu-latest".to_owned(),
        }]
    );
    assert!(
        comments.kept()[0]
            .body
            .contains("- `hub:test` failed in the job `hub+ubuntu-latest`.\n"),
        "{}",
        comments.kept()[0].body
    );
}

#[test]
fn a_second_result_edits_the_same_comment() {
    let mut world = workflow::machine(7, Branch::PullRequest);
    workflow::run_every_job(&mut world);
    let comments = FakeComments::default();
    world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    let first = comments.kept();
    world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    let kept = comments.kept();
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].writes, 2);
    assert_eq!(kept[0].marker, first[0].marker);
}

#[test]
fn a_job_that_left_nothing_behind_is_reported_as_failed() {
    let mut world = workflow::machine(8, Branch::PullRequest);
    world::finished(world.run(async |sys| workflow::jobs(sys).await));
    for id in ["core+ubuntu-latest", "hub+ubuntu-latest", "hub+linux-8cpu"] {
        world::finished(world.run(async |sys| workflow::run(sys, id).await));
    }
    let comments = FakeComments::default();
    let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    assert_eq!(result.outcome, RunOutcome::Failed);
    assert_eq!(
        result.failures,
        [
            CheckFailure::Lost {
                job: "portal+ubuntu-latest".to_owned()
            },
            CheckFailure::Unrecorded {
                task: "portal:build".parse().expect("an address")
            },
            CheckFailure::Unrecorded {
                task: "portal:test".parse().expect("an address")
            },
        ]
    );
    let body = &comments.kept()[0].body;
    assert!(
        body.starts_with("**The check failed.** ")
            && body.contains("\n- The job `portal+ubuntu-latest` left no summary: it died, was cancelled or never started.\n")
            && body.contains("\n- `portal:build` and `portal:test` have no record after the run, and no job ran them.\n"),
        "{body}"
    );
}

#[test]
fn a_run_with_no_plan_fails_the_check() {
    let mut world = workflow::machine(9, Branch::PullRequest);
    let comments = FakeComments::default();
    let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    assert_eq!(result.outcome, RunOutcome::Failed);
    assert_eq!(result.failures[0], CheckFailure::NoPlan);
}

#[test]
fn a_ci_job_of_a_pull_request_from_a_fork_is_refused() {
    let mut world = workflow::machine(10, Branch::PullRequest);
    store::from_fork(&mut world);
    let outcome = world.run(async |sys| workflow::jobs(sys).await);
    let error = outcome
        .finished()
        .expect("the run is not killed")
        .expect_err("the job is refused");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert!(
        error
            .to_string()
            .starts_with("this run writes to no prefix of the remote store"),
        "{error}"
    );
}

#[test]
fn a_ci_job_whose_event_cannot_be_read_is_refused() {
    let mut world = workflow::machine(12, Branch::PullRequest);
    world.files_mut().write("/runner/event.json", "not json");
    let outcome = world.run(async |sys| workflow::jobs(sys).await);
    let error = outcome
        .finished()
        .expect("the run is not killed")
        .expect_err("the job is refused");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
    assert!(
        error
            .to_string()
            .starts_with("the GitHub event of this pull request's run cannot be read"),
        "{error}"
    );
}

#[test]
fn a_job_of_no_top_level_project_is_refused() {
    let mut world = workflow::machine(11, Branch::PullRequest);
    let outcome = world.run(async |sys| workflow::run(sys, "hub/api+linux-8cpu").await);
    let error = outcome
        .finished()
        .expect("the run is not killed")
        .expect_err("the job is refused");
    assert_eq!(error.exit_status(), ExitStatus::Invalid);
}

/// An exclusive task runs alone, so continuous integration gives it a
/// machine of its own.
#[test]
fn an_exclusive_task_gets_a_job_of_its_own() {
    let mut world = workflow::machine(12, Branch::PullRequest);
    let hub = cloud::CLOUD
        .iter()
        .find(|(path, _)| *path == "apps/hub/urepo.toml")
        .expect("the fixture has hub")
        .1
        .replace(
            "run    = \"fake hub-test in=out/hub.txt\"\n",
            "run    = \"fake hub-test in=out/hub.txt\"\nexclusive = true\n",
        );
    world::write(&mut world, &[("apps/hub/urepo.toml", &hub)]);
    let view = world::finished(world.run(async |sys| workflow::jobs(sys).await));
    assert!(
        ids(&view).contains(&"hub:test+ubuntu-latest"),
        "{:?}",
        ids(&view)
    );
    let hub_job = view
        .jobs
        .iter()
        .find(|job| job.id == "hub+ubuntu-latest")
        .expect("hub's other tasks keep their job");
    assert_eq!(hub_job.stale, ["hub:build".parse().expect("an address")]);
    let alone =
        world::finished(world.run(async |sys| workflow::run(sys, "hub:test+ubuntu-latest").await));
    assert_eq!(alone.project.as_str(), "hub");
    let ran: Vec<String> = alone
        .run
        .tasks
        .iter()
        .map(|report| report.task.to_string())
        .collect();
    assert_eq!(ran, ["core:build", "hub:build", "hub:test"]);
    let mut world = workflow::machine(14, Branch::PullRequest);
    world::write(&mut world, &[("apps/hub/urepo.toml", &hub)]);
    workflow::run_every_job(&mut world);
    let comments = FakeComments::default();
    let result = world::finished(world.run(async |sys| workflow::result(sys, &comments).await));
    assert_eq!(
        result.outcome,
        RunOutcome::Succeeded,
        "{:?}",
        result.failures
    );
}

#[test]
fn a_job_of_a_task_that_is_not_exclusive_is_refused() {
    let mut world = workflow::machine(13, Branch::PullRequest);
    let error = world
        .run(async |sys| workflow::run(sys, "hub:test+ubuntu-latest").await)
        .finished()
        .expect("not killed")
        .expect_err("hub:test runs in hub's job");
    assert!(
        error.to_string().contains("hub:test+ubuntu-latest"),
        "{error}"
    );
}
