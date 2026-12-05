//! The outputs of the design, one golden file each in `tests/golden`, and
//! how a run of `urepo` is held against them.

use std::fs;
use std::path::Path;

use crate::acme::Acme;

/// One command of a golden file, and what it prints.
pub(crate) struct Expected {
    /// The words after `urepo`.
    pub(crate) arguments: Vec<String>,
    /// What it prints.
    pub(crate) output: String,
}

/// The commands of the golden file `name`. Each starts with `$ urepo`, and
/// a blank line comes before each command after the first.
pub(crate) fn read(name: &str) -> Vec<Expected> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.txt"));
    let text = fs::read_to_string(&path).expect("the golden file is there");
    let mut commands: Vec<Expected> = Vec::new();
    for line in text.lines() {
        if let Some(command) = line.strip_prefix("$ urepo") {
            if let Some(last) = commands.last_mut()
                && last.output.ends_with("\n\n")
            {
                last.output.pop();
            }
            commands.push(Expected {
                arguments: command.split_whitespace().map(str::to_owned).collect(),
                output: String::new(),
            });
        } else if let Some(last) = commands.last_mut() {
            last.output.push_str(line);
            last.output.push('\n');
        }
    }
    commands
}

/// Runs each command of the golden file `name` in `acme`, and checks that it
/// prints what the file holds, byte for byte, with each time as `#s`.
pub(crate) fn check(acme: &Acme, name: &str) {
    for expected in read(name) {
        let arguments: Vec<&str> = expected.arguments.iter().map(String::as_str).collect();
        let run = acme.urepo(&arguments);
        assert_eq!(run.status, 0, "urepo {arguments:?} failed:\n{}", run.err);
        assert_eq!(
            run.out,
            acme.shown(&expected.output),
            "urepo {} does not print what {name}.txt holds",
            arguments.join(" ")
        );
    }
}
