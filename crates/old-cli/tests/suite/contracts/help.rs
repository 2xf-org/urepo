//! The help of `urepo` and of each group: every subcommand and flag name.

use crate::support::example::Example;

#[test]
#[ignore = "old docs replaced"]
fn the_help_of_urepo_and_of_each_group() {
    let example = Example::new("tally");
    example.freeze("help", &["--help"]);
    for group in [
        "run", "ci", "config", "project", "release", "stack", "store", "task", "tool",
    ] {
        example.freeze(&format!("{group}-help"), &[group, "--help"]);
    }
}
