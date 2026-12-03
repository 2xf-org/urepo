//! The environment a GitHub Actions job provides to `urepo`: continuous
//! integration detection, whether the job writes the remote store, step
//! outputs and the step summary.
//!
//! Continuous integration is a caller whose `GITHUB_ACTIONS` is `true`;
//! anything else is a laptop.

use std::path::PathBuf;

use urepo_sys::Sys;

/// The variable GitHub Actions sets to `true` in every job.
const ACTIONS: &str = "GITHUB_ACTIONS";

/// The variable that names the file of the step's outputs.
const OUTPUT: &str = "GITHUB_OUTPUT";

/// The variable that names the file of the step's summary, in Markdown.
const SUMMARY: &str = "GITHUB_STEP_SUMMARY";

/// The variable that names the triggering event, such as `push`.
const EVENT_NAME: &str = "GITHUB_EVENT_NAME";

/// The variable that holds the ref the workflow runs on, such as
/// `refs/heads/main`.
const REF: &str = "GITHUB_REF";

/// Whether this job of GitHub Actions writes `trusted` in the remote store:
/// a `push` to `main_branch`. A pull request's run, every other run and a
/// caller outside GitHub Actions only read the store.
pub(crate) fn writes_trusted(sys: &dyn Sys, main_branch: &str) -> bool {
    running(sys)
        && sys.variable(EVENT_NAME).as_deref() == Some("push")
        && sys.variable(REF).as_deref() == Some(format!("refs/heads/{main_branch}").as_str())
}

/// Whether the caller is a job of GitHub Actions.
#[must_use]
pub fn running(sys: &dyn Sys) -> bool {
    sys.variable(ACTIONS).as_deref() == Some("true")
}

/// Appends the line `<name>=<value>` to the file that `GITHUB_OUTPUT`
/// names, and returns that file, or `None` when the variable is not set.
/// `value` must be one line, as compact JSON is.
///
/// # Errors
///
/// When the world refuses to read, write or rename the file.
///
/// # Panics
///
/// When `value` holds a line break, which GitHub would read as a second
/// output.
pub(crate) fn append_output(
    sys: &dyn Sys,
    name: &str,
    value: &str,
) -> urepo_sys::Result<Option<PathBuf>> {
    assert!(
        !value.contains('\n'),
        "the caller passes one line, such as compact JSON"
    );
    append(sys, OUTPUT, &format!("{name}={value}\n"))
}

/// Appends `markdown` to the file that `GITHUB_STEP_SUMMARY` names, which
/// GitHub shows on the run's page, and returns that file, or `None` when
/// the variable is not set.
///
/// # Errors
///
/// When the world refuses to read, write or rename the file.
pub(crate) fn append_summary(sys: &dyn Sys, markdown: &str) -> urepo_sys::Result<Option<PathBuf>> {
    append(sys, SUMMARY, markdown)
}

/// Appends `text` to the file the variable `name` names, on a line of its
/// own. The file is read and replaced whole, so a reader never sees half a
/// line.
fn append(sys: &dyn Sys, name: &str, text: &str) -> urepo_sys::Result<Option<PathBuf>> {
    let Some(path) = sys
        .variable(name)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
    else {
        return Ok(None);
    };
    let mut bytes = match sys.metadata(&path)? {
        Some(_) => sys.read(&path)?,
        None => Vec::new(),
    };
    if !bytes.is_empty() && !bytes.ends_with(b"\n") {
        bytes.push(b'\n');
    }
    bytes.extend_from_slice(text.as_bytes());
    urepo_sys::replace(sys, &path, &bytes)?;
    Ok(Some(path))
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    /// A job of GitHub Actions started for `event` on `reference`.
    fn job(event: &str, reference: &str) -> World {
        let mut world = World::new(1);
        world.set_variable(ACTIONS, "true");
        world.set_variable(EVENT_NAME, event);
        world.set_variable(REF, reference);
        world
    }

    fn writes(world: &mut World, main_branch: &str) -> bool {
        world
            .run(async |sys| writes_trusted(sys, main_branch))
            .finished()
            .expect("not killed")
    }

    #[test]
    fn only_a_push_to_the_main_branch_writes_trusted() {
        assert!(writes(&mut job("push", "refs/heads/main"), "main"));
        assert!(writes(&mut job("push", "refs/heads/trunk"), "trunk"));
        assert!(!writes(&mut job("push", "refs/heads/trunk"), "main"));
        assert!(!writes(&mut job("push", "refs/heads/feature"), "main"));
        for event in [
            "pull_request",
            "workflow_dispatch",
            "workflow_run",
            "schedule",
            "",
        ] {
            assert!(
                !writes(&mut job(event, "refs/heads/main"), "main"),
                "{event}"
            );
        }
    }

    #[test]
    fn outside_github_actions_nothing_is_written() {
        let mut world = job("push", "refs/heads/main");
        world.set_variable(ACTIONS, "false");
        assert!(!writes(&mut world, "main"));
    }
}
