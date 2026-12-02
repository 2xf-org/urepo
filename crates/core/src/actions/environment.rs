//! The environment a GitHub Actions job provides to `urepo`: continuous
//! integration detection, step outputs, and workflow run identity.
//!
//! Continuous integration is a caller whose `GITHUB_ACTIONS` is `true`;
//! anything else is a laptop.

use std::path::PathBuf;

use urepo_sys::Sys;

/// The variable GitHub Actions sets to `true` in every job.
const ACTIONS: &str = "GITHUB_ACTIONS";

/// The variable that names the file of the step's outputs.
const OUTPUT: &str = "GITHUB_OUTPUT";

/// The variable that names the JSON file of the triggering GitHub event.
const EVENT_PATH: &str = "GITHUB_EVENT_PATH";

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
