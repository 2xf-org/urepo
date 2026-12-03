//! The environment a GitHub Actions job provides to `urepo`: continuous
//! integration detection, the job's role in the remote store, step outputs,
//! and workflow run identity.
//!
//! Continuous integration is a caller whose `GITHUB_ACTIONS` is `true`;
//! anything else is a laptop.

use std::path::PathBuf;

use serde::Deserialize;
use urepo_sys::Sys;

/// The variable GitHub Actions sets to `true` in every job.
const ACTIONS: &str = "GITHUB_ACTIONS";

/// The variable that names the file of the step's outputs.
const OUTPUT: &str = "GITHUB_OUTPUT";

/// The variable that names the file a step appends its Markdown summary to.
const STEP_SUMMARY: &str = "GITHUB_STEP_SUMMARY";

/// The variable that names the JSON file of the triggering GitHub event.
const EVENT_PATH: &str = "GITHUB_EVENT_PATH";

/// The variable that names the triggering event, such as `push`.
const EVENT_NAME: &str = "GITHUB_EVENT_NAME";

/// The variable that holds the ref the workflow runs on, such as
/// `refs/heads/main`.
const REF: &str = "GITHUB_REF";

/// The variable that holds the repository as `owner/name`.
const REPOSITORY: &str = "GITHUB_REPOSITORY";

/// The variable that holds the account that started the workflow run.
const ACTOR: &str = "GITHUB_ACTOR";

/// The account Dependabot opens its pull requests as.
const DEPENDABOT: &str = "dependabot[bot]";

/// Where a job of GitHub Actions may write in the remote store.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StoreRole {
    /// A run on the main branch, for a push, a schedule or a manual dispatch.
    Trusted,
    /// A run for the pull request with this number, opened from a branch of
    /// the same repository by someone other than Dependabot.
    PullRequest(u64),
}

/// The event file of a `pull_request` event that cannot be read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct UnreadableEvent {
    /// What is wrong with it.
    pub(crate) reason: String,
}

/// The parts of a `pull_request` event the role reads.
#[derive(Deserialize)]
struct PullRequestEvent {
    pull_request: PullRequest,
}

#[derive(Deserialize)]
struct PullRequest {
    number: u64,
    head: Head,
    user: Option<Account>,
}

#[derive(Deserialize)]
struct Head {
    /// `None` when the fork the pull request came from was deleted.
    repo: Option<Repository>,
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Deserialize)]
struct Account {
    login: String,
}

/// The role of this job in the remote store, from the event that started it:
/// [`StoreRole::Trusted`] for a `push`, `schedule` or `workflow_dispatch` on
/// `main_branch`, [`StoreRole::PullRequest`] for a `pull_request` from a
/// branch of this repository that Dependabot did not open, and `None` for
/// every other run and outside GitHub Actions.
///
/// # Errors
///
/// When a `pull_request` event has no readable event file.
pub(crate) fn store_role(
    sys: &dyn Sys,
    main_branch: &str,
) -> Result<Option<StoreRole>, UnreadableEvent> {
    if !running(sys) {
        return Ok(None);
    }
    match sys.variable(EVENT_NAME).as_deref() {
        Some("push" | "schedule" | "workflow_dispatch") => {
            let main = format!("refs/heads/{main_branch}");
            Ok((sys.variable(REF).as_deref() == Some(main.as_str())).then_some(StoreRole::Trusted))
        }
        Some("pull_request") => pull_request_role(sys),
        _ => Ok(None),
    }
}

/// The role of a `pull_request` run.
fn pull_request_role(sys: &dyn Sys) -> Result<Option<StoreRole>, UnreadableEvent> {
    let (path, bytes) = match event_bytes(sys) {
        Ok(Some(event)) => event,
        Ok(None) => {
            return Err(UnreadableEvent {
                reason: format!("{EVENT_PATH} is not set"),
            });
        }
        Err(error) => {
            return Err(UnreadableEvent {
                reason: error.to_string(),
            });
        }
    };
    let event: PullRequestEvent =
        serde_json::from_slice(&bytes).map_err(|error| UnreadableEvent {
            reason: format!("{} is not a pull request's event: {error}", path.display()),
        })?;
    let pull_request = event.pull_request;
    let repository = sys.variable(REPOSITORY);
    let same_repository = pull_request
        .head
        .repo
        .is_some_and(|head| Some(head.full_name) == repository);
    let dependabot = sys.variable(ACTOR).as_deref() == Some(DEPENDABOT)
        || pull_request
            .user
            .is_some_and(|user| user.login == DEPENDABOT);
    Ok((same_repository && !dependabot).then_some(StoreRole::PullRequest(pull_request.number)))
}

/// The variable that holds the number of the workflow run.
pub(crate) const RUN_ID: &str = "GITHUB_RUN_ID";

/// The variable that holds which attempt at the workflow run this is.
const RUN_ATTEMPT: &str = "GITHUB_RUN_ATTEMPT";

/// Whether the caller is a job of GitHub Actions.
pub(crate) fn running(sys: &dyn Sys) -> bool {
    sys.variable(ACTIONS).as_deref() == Some("true")
}

/// One workflow run of GitHub Actions, and which attempt at it this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RunIdentity {
    pub(crate) run: u64,
    pub(crate) attempt: u64,
}

/// A variable of the workflow run that is missing or is not a number.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NotANumber {
    /// [`RUN_ID`] or [`RUN_ATTEMPT`].
    pub(crate) name: &'static str,
    /// Its value, when it has one.
    pub(crate) value: Option<String>,
}

/// The workflow run the caller is a job of, or `None` when [`RUN_ID`] is
/// not set. A missing or empty [`RUN_ATTEMPT`] is the first attempt.
///
/// # Errors
///
/// When [`RUN_ID`] is set and is not a number, or [`RUN_ATTEMPT`] is set
/// and is not a number.
pub(crate) fn run_identity(sys: &dyn Sys) -> Result<Option<RunIdentity>, NotANumber> {
    if sys.variable(RUN_ID).is_none() {
        return Ok(None);
    }
    Ok(Some(RunIdentity {
        run: number(sys, RUN_ID, None)?,
        attempt: number(sys, RUN_ATTEMPT, Some(1))?,
    }))
}

/// The variable `name` as a number, or `default` when it is not set.
fn number(sys: &dyn Sys, name: &'static str, default: Option<u64>) -> Result<u64, NotANumber> {
    let value = sys.variable(name).filter(|value| !value.is_empty());
    match (&value, default) {
        (None, Some(default)) => Ok(default),
        _ => value
            .as_deref()
            .and_then(|text| text.parse().ok())
            .ok_or(NotANumber { name, value }),
    }
}

/// Appends the line `<name>=<value>` to the file that `GITHUB_OUTPUT`
/// names, and returns that file, or `None` when the variable is not set.
/// `value` must be one line, as compact JSON is.
///
/// The file is read and replaced whole, so a reader never sees half a line.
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
    let Some(path) = sys
        .variable(OUTPUT)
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
    bytes.extend_from_slice(format!("{name}={value}\n").as_bytes());
    urepo_sys::replace(sys, &path, &bytes)?;
    Ok(Some(path))
}

/// Appends `markdown` to the file that `GITHUB_STEP_SUMMARY` names, and
/// returns that file, or `None` when the variable is not set.
///
/// # Errors
///
/// When the world refuses to read, write or rename the file.
pub(crate) fn append_summary(sys: &dyn Sys, markdown: &str) -> urepo_sys::Result<Option<PathBuf>> {
    let Some(path) = sys
        .variable(STEP_SUMMARY)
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
    bytes.extend_from_slice(markdown.as_bytes());
    urepo_sys::replace(sys, &path, &bytes)?;
    Ok(Some(path))
}

/// Reads the event file named by `GITHUB_EVENT_PATH`, or returns `None` when
/// the variable is unset or empty.
///
/// # Errors
///
/// When the world refuses to read the file.
pub(crate) fn event_bytes(sys: &dyn Sys) -> urepo_sys::Result<Option<(PathBuf, Vec<u8>)>> {
    let Some(path) = sys
        .variable(EVENT_PATH)
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
    else {
        return Ok(None);
    };
    let bytes = sys.read(&path)?;
    Ok(Some((path, bytes)))
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::World;

    use super::*;

    /// The event file of every `pull_request` world.
    const EVENT: &str = "/runner/event.json";

    /// A job of GitHub Actions in `acme/shop`, started by `alice` for
    /// `event` on `reference`.
    fn job(event: &str, reference: &str) -> World {
        let mut world = World::new(1);
        world.set_variable(ACTIONS, "true");
        world.set_variable(REPOSITORY, "acme/shop");
        world.set_variable(ACTOR, "alice");
        world.set_variable(EVENT_NAME, event);
        world.set_variable(REF, reference);
        world
    }

    /// A job for pull request 7, from a branch of `head` opened by `user`.
    fn pull_request(head: &str, user: &str) -> World {
        let mut world = job("pull_request", "refs/pull/7/merge");
        world.set_variable(EVENT_PATH, EVENT);
        let payload = format!(
            r#"{{"pull_request":{{"number":7,"head":{{"repo":{{"full_name":"{head}"}}}},"user":{{"login":"{user}"}}}}}}"#
        );
        world.files_mut().write(EVENT, payload);
        world
    }

    fn role(world: &mut World, main_branch: &str) -> Result<Option<StoreRole>, UnreadableEvent> {
        world
            .run(async |sys| store_role(sys, main_branch))
            .finished()
            .expect("not killed")
    }

    #[test]
    fn a_push_schedule_or_dispatch_on_the_main_branch_is_trusted() {
        for event in ["push", "schedule", "workflow_dispatch"] {
            let mut world = job(event, "refs/heads/main");
            assert_eq!(
                role(&mut world, "main"),
                Ok(Some(StoreRole::Trusted)),
                "{event}"
            );
        }
    }

    #[test]
    fn the_main_branch_is_the_one_given() {
        let mut world = job("push", "refs/heads/trunk");
        assert_eq!(role(&mut world, "trunk"), Ok(Some(StoreRole::Trusted)));
        assert_eq!(role(&mut world, "main"), Ok(None));
    }

    #[test]
    fn a_push_to_another_branch_writes_nothing() {
        let mut world = job("push", "refs/heads/feature");
        assert_eq!(role(&mut world, "main"), Ok(None));
    }

    #[test]
    fn another_event_writes_nothing() {
        for event in ["pull_request_target", "release", "merge_group", ""] {
            let mut world = job(event, "refs/heads/main");
            assert_eq!(role(&mut world, "main"), Ok(None), "{event}");
        }
    }

    #[test]
    fn a_pull_request_from_this_repository_writes_its_own_prefix() {
        let mut world = pull_request("acme/shop", "alice");
        assert_eq!(
            role(&mut world, "main"),
            Ok(Some(StoreRole::PullRequest(7)))
        );
    }

    #[test]
    fn a_pull_request_from_a_fork_writes_nothing() {
        let mut world = pull_request("mallory/shop", "mallory");
        assert_eq!(role(&mut world, "main"), Ok(None));
    }

    #[test]
    fn a_pull_request_from_a_deleted_fork_writes_nothing() {
        let mut world = job("pull_request", "refs/pull/7/merge");
        world.set_variable(EVENT_PATH, EVENT);
        world.files_mut().write(
            EVENT,
            r#"{"pull_request":{"number":7,"head":{"repo":null},"user":null}}"#,
        );
        assert_eq!(role(&mut world, "main"), Ok(None));
    }

    #[test]
    fn a_pull_request_of_dependabot_writes_nothing() {
        let mut opened = pull_request("acme/shop", DEPENDABOT);
        assert_eq!(role(&mut opened, "main"), Ok(None));
        let mut started = pull_request("acme/shop", "alice");
        started.set_variable(ACTOR, DEPENDABOT);
        assert_eq!(role(&mut started, "main"), Ok(None));
    }

    #[test]
    fn a_pull_request_without_its_event_is_an_error() {
        let mut unset = job("pull_request", "refs/pull/7/merge");
        assert_eq!(
            role(&mut unset, "main"),
            Err(UnreadableEvent {
                reason: "GITHUB_EVENT_PATH is not set".to_owned()
            })
        );
        let mut garbled = pull_request("acme/shop", "alice");
        garbled.files_mut().write(EVENT, "{}");
        let error = role(&mut garbled, "main").expect_err("the event names no pull request");
        assert!(
            error
                .reason
                .starts_with("/runner/event.json is not a pull request's event"),
            "{}",
            error.reason
        );
    }

    #[test]
    fn outside_github_actions_nothing_is_written() {
        let mut world = job("push", "refs/heads/main");
        world.set_variable(ACTIONS, "");
        assert_eq!(role(&mut world, "main"), Ok(None));
        let mut laptop = pull_request("acme/shop", "alice");
        laptop.set_variable(ACTIONS, "false");
        assert_eq!(role(&mut laptop, "main"), Ok(None));
    }
}
