//! The stand-in programs that the tasks, the deploys, and the services
//! call. Each track keeps its programs, their failures, and their
//! behaviour in its own file. This file joins them.

use std::collections::BTreeSet;
use std::path::Path;

mod deploys;
mod extensions;
mod js;
mod projects;
mod pulumi;
pub(crate) mod railway;
mod services;
mod tasks;
pub(crate) mod tools;
mod wrangler;

/// The failure of a test, which every stand-in prints when no line of
/// [`FAILURES`] names its command.
const TEST_FAILURE: &str = "FAILED tests/test_prices.py::test_total - assert 3 == 4";

/// What a stand-in prints when it fails, for each command whose failure a
/// golden file shows, by its program and first word.
pub(crate) const FAILURES: [&[(&str, &str)]; 7] = [
    projects::FAILURES,
    deploys::FAILURES,
    railway::FAILURES,
    wrangler::FAILURES,
    pulumi::FAILURES,
    tools::FAILURES,
    services::FAILURES,
];

/// The name of each stand-in program, one time each.
pub(crate) fn programs() -> BTreeSet<&'static str> {
    [
        projects::PROGRAMS,
        js::PROGRAMS,
        tasks::PROGRAMS,
        deploys::PROGRAMS,
        railway::PROGRAMS,
        wrangler::PROGRAMS,
        pulumi::PROGRAMS,
        tools::PROGRAMS,
        services::PROGRAMS,
        extensions::PROGRAMS,
    ]
    .into_iter()
    .flatten()
    .copied()
    .collect()
}

/// The shell function `fail` of the stand-in `program`: it prints what the
/// command prints when it fails, and exits with 1.
pub(crate) fn failure(program: &str) -> String {
    let mut cases = String::new();
    for (command, line) in FAILURES.into_iter().flatten() {
        if command.split(' ').next() == Some(program) {
            cases.push_str(&format!("    \"{command}\") echo \"{line}\" ;;\n"));
        }
    }
    format!(
        "fail() {{\n  case \"{program} $1\" in\n{cases}    *) echo \"{TEST_FAILURE}\" ;;\n  esac\n  exit 1\n}}"
    )
}

/// What each stand-in does beside its log, as shell that reads `$program`
/// and the arguments. `login` holds the login that `gh` prints.
pub(crate) fn behaviour(login: &Path) -> String {
    [
        projects::BEHAVIOUR.to_owned(),
        js::BEHAVIOUR.to_owned(),
        deploys::behaviour(login),
        railway::BEHAVIOUR.to_owned(),
        wrangler::BEHAVIOUR.to_owned(),
        pulumi::BEHAVIOUR.to_owned(),
        tools::BEHAVIOUR.to_owned(),
        services::BEHAVIOUR.to_owned(),
        extensions::BEHAVIOUR.to_owned(),
    ]
    .concat()
}
