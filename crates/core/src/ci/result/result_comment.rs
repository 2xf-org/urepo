//! The Markdown of the comment `urepo ci result` keeps on a pull request: the
//! tasks that ran with their durations and how many were current, then for
//! each environment the projects the change would release.

use std::fmt::Write;

use crate::ci::result::ci_result_view::{CheckFailure, CiResultView};
use crate::model::{ProjectName, words};
use crate::run::TaskState;

/// The comment for `view`, whose `comment` field it ignores.
pub(crate) fn render(view: &CiResultView) -> String {
    let mut text = String::from("### Tasks\n\n");
    let current = words::count(view.current, "task was", "tasks were");
    if view.ran.is_empty() {
        let _ = writeln!(text, "No task ran; {current} current.");
    } else {
        let ran = words::count(view.ran.len(), "task", "tasks");
        let _ = writeln!(text, "{ran} ran and {current} current.\n");
        text.push_str("| Task | Time |\n| --- | --- |\n");
        for task in &view.ran {
            let time = task.milliseconds.map(words::duration).unwrap_or_default();
            let _ = writeln!(text, "| `{}` | {time} |", task.task);
        }
    }
    if !view.failures.is_empty() {
        text.push_str("\n### Failures\n\n");
        for failure in &view.failures {
            let _ = writeln!(text, "- {}", sentence(failure));
        }
    }
    if !view.environments.is_empty() {
        text.push_str(
            "\n### Releases\n\n| Environment | Affected | Untouched |\n| --- | --- | --- |\n",
        );
        for impact in &view.environments {
            let _ = writeln!(
                text,
                "| {} | {} | {} |",
                impact.environment,
                names(&impact.affected),
                names(&impact.untouched)
            );
        }
    }
    text
}

/// One failure as a sentence.
fn sentence(failure: &CheckFailure) -> String {
    match failure {
        CheckFailure::Task { task, state, job } => {
            let state = if *state == TaskState::Blocked {
                "was blocked"
            } else {
                "failed"
            };
            format!("`{task}` {state} in the job `{job}`.")
        }
        CheckFailure::Stopped { job, error } => {
            format!("The job `{job}` stopped before its tasks finished: {error}.")
        }
        CheckFailure::Lost { job } => format!(
            "The job `{job}` left nothing in the store: it died, was cancelled or never started."
        ),
        CheckFailure::Unrecorded { task } => {
            format!("`{task}` has no record after the run, and no job ran it.")
        }
        CheckFailure::NoPlan => {
            "`urepo ci jobs` left no list of jobs in the store, so the run cannot be checked."
                .to_owned()
        }
    }
}

/// The projects as code spans, or `none`.
fn names(projects: &[ProjectName]) -> String {
    if projects.is_empty() {
        return "none".to_owned();
    }
    let spans: Vec<String> = projects
        .iter()
        .map(|project| format!("`{project}`"))
        .collect();
    spans.join(", ")
}
