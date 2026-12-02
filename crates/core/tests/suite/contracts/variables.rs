//! `golden/variables.txt`: which variables of the caller each scenario
//! reads, from the world's trace, and the whole environment the first task
//! process of a run sees. A consolidation of the readers of a variable must
//! leave both as they are.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::Arc;

use urepo_core::run::TaskRunRequest;
use urepo_sys::sim::World;

use crate::support::atlas::{self, LINUX};
use std::sync::Mutex;

use super::{github, store};
use crate::support::golden;
use crate::support::process::Started;

/// The names of the variables `world` was asked for, sorted, with
/// `(all)` when the whole environment was read.
fn read(world: &World) -> Vec<String> {
    let names: BTreeSet<String> = world
        .trace()
        .steps()
        .iter()
        .filter_map(|step| {
            let rest = step.text.strip_prefix("variable")?;
            match rest.strip_prefix(' ') {
                Some(named) => named.split_whitespace().next().map(str::to_owned),
                None => rest.starts_with('s').then(|| "(all variables)".to_owned()),
            }
        })
        .collect();
    names.into_iter().collect()
}

fn section(text: &mut String, title: &str, world: &World) {
    writeln!(
        text,
        "# {title}: variables read\n{}\n",
        read(world).join("\n")
    )
    .expect("a string");
}

fn first_process(text: &mut String, title: &str, started: &Mutex<Vec<Started>>) {
    let started = started.lock().expect("no handler panicked");
    let first = started.first().expect("a task process started");
    writeln!(text, "# {title}: the environment of `{}`", first.script).expect("a string");
    for (name, value) in &first.variables {
        writeln!(text, "{name}={value}").expect("a string");
    }
    text.push('\n');
}

#[test]
fn the_variables_each_scenario_reads() {
    let mut text = String::new();

    let started: Arc<Mutex<Vec<Started>>> = Arc::default();
    let mut world = atlas::world(1, LINUX, Arc::clone(&started));
    atlas::run_all(&mut world);
    section(&mut text, "every task of atlas, on a laptop", &world);
    first_process(&mut text, "every task of atlas, on a laptop", &started);

    let mut shared = store::shared_world(1);
    atlas::run(&mut shared, "test", &TaskRunRequest::default());
    section(
        &mut text,
        "`urepo run test` with UREPO_STORE_WRITE=pr/1042",
        &shared,
    );

    let (check, _) = github::check_scenario();
    section(
        &mut text,
        "`urepo ci jobs`, `urepo ci run` and `urepo ci result`",
        &check,
    );

    let (release, _) = github::release_scenario();
    section(&mut text, "the release scenario", &release);

    golden::assert_golden("variables.txt", &text);
}
