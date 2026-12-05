//! The scripted processes that run the fixtures' tasks.
//!
//! Every task runs `fake <label> [in=<path>]... [out=<path>] [strip] [fail]
//! [ms=<n>] [echo=<variable>] [failif=<path>]`, which the world answers: it
//! reads each `in` file of the project folder, writes to `out` its label and
//! the inputs it read (without `#` lines under `strip`), prints `ran
//! <label>` and the value of `echo`, lasts `ms` milliseconds (50 by
//! default), and exits 1 under `fail` or when the file `failif` exists. A
//! changed input changes the output; an unchanged one, or a changed comment
//! under `strip`, does not.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use urepo_sys::sim::{Behaviour, Invocation, World};

/// One process the world started for a task.
#[derive(Clone, Debug)]
pub(crate) struct Started {
    pub(crate) script: String,
    pub(crate) variables: BTreeMap<String, String>,
}

/// Answers `fake` scripts and every git command, and keeps every `fake`
/// invocation in `started`. A handler added before this one answers first.
pub(crate) fn serve_into(world: &mut World, started: Arc<Mutex<Vec<Started>>>) {
    world.process(|invocation| (invocation.command.program == "git").then(|| Behaviour::exit(0)));
    world.process(move |invocation| {
        let script = invocation.script()?;
        if !script.starts_with("fake ") {
            return None;
        }
        started
            .lock()
            .expect("no handler panics holding it")
            .push(Started {
                script: script.to_owned(),
                variables: invocation.command.variables.clone(),
            });
        Some(fake(invocation, script))
    });
}

/// Answers `fake` scripts and every git command.
pub(crate) fn serve(world: &mut World) {
    serve_into(world, Arc::default());
}

/// What a `fake` script does.
fn fake(invocation: &Invocation<'_>, script: &str) -> Behaviour {
    let mut words = script.split_whitespace().skip(1);
    let label = words.next().unwrap_or_default();
    let mut content = format!("{label}\n");
    let mut output = None;
    let mut strip = false;
    let mut fail = false;
    let mut milliseconds = 50;
    let mut echo = String::new();
    let mut inputs = Vec::new();
    for word in words {
        if let Some(path) = word.strip_prefix("in=") {
            inputs.push(path);
        } else if let Some(path) = word.strip_prefix("out=") {
            output = Some(path);
        } else if let Some(count) = word.strip_prefix("ms=") {
            milliseconds = count.parse().expect("the fixture is valid");
        } else if let Some(name) = word.strip_prefix("echo=") {
            echo = format!("{}\n", invocation.variable(name).unwrap_or_default());
        } else if let Some(path) = word.strip_prefix("failif=") {
            fail |= invocation.read(path).is_some();
        } else if word == "strip" {
            strip = true;
        } else if word == "fail" {
            fail = true;
        }
    }
    for path in inputs {
        let text = String::from_utf8_lossy(invocation.read(path).unwrap_or_default()).into_owned();
        for line in text.lines() {
            if !(strip && line.starts_with('#')) {
                content.push_str(line);
                content.push('\n');
            }
        }
    }
    let mut behaviour = Behaviour::exit(i32::from(fail))
        .stdout(format!("ran {label}\n{echo}"))
        .lasting(Duration::from_millis(milliseconds));
    if let Some(path) = output {
        behaviour = behaviour.writes(path, content);
    }
    behaviour
}
