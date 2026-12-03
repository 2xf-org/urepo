//! The Markdown of the comment `urepo ci result` keeps on a pull request: one
//! line with how many tasks ran and how many were current, what failed, and a
//! folded section with the tasks that ran and, for each environment, the
//! projects the change would release.

use std::fmt::Write;

use crate::ci::result::ci_result_view::{CheckFailure, CiResultView};
use crate::model::{ProjectName, TaskAddress, words};
use crate::run::TaskState;

/// The comment for `view`, whose `comment` field it ignores.
pub(crate) fn render(view: &CiResultView) -> String {
    let current = words::count(view.current, "task was", "tasks were");
    let headline = if view.ran.is_empty() {
        format!("No task ran; {current} current.")
    } else {
        let ran = words::count(view.ran.len(), "task", "tasks");
        format!("{ran} ran and {current} current.")
    };
    let mut text = String::new();
    if view.failures.is_empty() {
        let _ = writeln!(text, "{headline}");
    } else {
        let _ = writeln!(text, "**The check failed.** {headline}\n");
        for line in failure_lines(&view.failures) {
            let _ = writeln!(text, "- {line}");
        }
    }
    let summary = match (view.ran.is_empty(), view.environments.is_empty()) {
        (true, true) => return text,
        (false, true) => "Tasks",
        (true, false) => "Releases",
        (false, false) => "Tasks and releases",
    };
    let _ = write!(text, "\n<details><summary>{summary}</summary>\n\n");
    if !view.ran.is_empty() {
        text.push_str("| Task | Time |\n| --- | --- |\n");
        for task in &view.ran {
            let time = task.milliseconds.map(words::duration).unwrap_or_default();
            let _ = writeln!(text, "| `{}` | {time} |", task.task);
        }
        text.push('\n');
    }
    if !view.environments.is_empty() {
        text.push_str("| Environment | Affected | Untouched |\n| --- | --- | --- |\n");
        for impact in &view.environments {
            let _ = writeln!(
                text,
                "| {} | {} | {} |",
                impact.environment,
                names(&impact.affected),
                names(&impact.untouched)
            );
        }
        text.push('\n');
    }
    text.push_str("</details>\n");
    text
}

/// The failures as sentences, with every job that left no summary in one
/// sentence and every task without a record in another.
fn failure_lines(failures: &[CheckFailure]) -> Vec<String> {
    let mut lines = Vec::new();
    let mut lost: Vec<&str> = Vec::new();
    let mut unrecorded: Vec<&TaskAddress> = Vec::new();
    let mut no_plan = false;
    for failure in failures {
        match failure {
            CheckFailure::Task { task, state, job } => {
                let state = if *state == TaskState::Blocked {
                    "was blocked"
                } else {
                    "failed"
                };
                lines.push(format!("`{task}` {state} in the job `{job}`."));
            }
            CheckFailure::Stopped { job, error } => {
                lines.push(format!(
                    "The job `{job}` stopped before its tasks finished: {error}."
                ));
            }
            CheckFailure::Lost { job } => lost.push(job),
            CheckFailure::Unrecorded { task } => unrecorded.push(task),
            CheckFailure::NoPlan => no_plan = true,
        }
    }
    match lost.as_slice() {
        [] => {}
        [job] => lines.push(format!(
            "The job `{job}` left no summary: it died, was cancelled or never started."
        )),
        jobs => lines.push(format!(
            "The jobs {} left no summary: they died, were cancelled or never started.",
            spans(jobs)
        )),
    }
    match unrecorded.as_slice() {
        [] => {}
        [task] => lines.push(format!(
            "`{task}` has no record after the run, and no job ran it."
        )),
        tasks => lines.push(format!(
            "{} have no record after the run, and no job ran them.",
            spans(tasks)
        )),
    }
    if no_plan {
        lines
            .push("`urepo ci jobs` left no list of jobs, so the run cannot be checked.".to_owned());
    }
    lines
}

/// The values as code spans joined as a sentence joins names.
fn spans<T: std::fmt::Display>(values: &[T]) -> String {
    words::names(values.iter().map(|value| format!("`{value}`")))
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
