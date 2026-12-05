# urepo documentation

Read the tutorial first. Then read the concept page of each area that you use, and use the reference pages to find exact commands and keys.

## Get started

- [Tutorial](tutorial.md): make a workspace of three projects from an empty folder, run its tasks, and pin a tool.

## Concepts

- [Workspaces and projects](concepts/workspace.md): the nine words of urepo, the address forms, and how urepo finds and connects projects.
- [Tasks, keys, and the store](concepts/tasks.md): where tasks come from, how urepo finds a stale task, and where it keeps the results.
- [Tools and stacks](concepts/tools-and-stacks.md): how urepo pins and installs tools, and how it gives each worktree its own Compose stacks.
- [Releases](concepts/releases.md): how a release moves a project through a chain of environments, with GitHub as the only state.
- [Extensions](concepts/extensions.md): what the built-in extensions `cargo`, `uv`, `js`, and `pulumi` do, and how a local extension adds a language.

## Guides

- [Continuous integration](guides/ci.md): configure the GitHub Actions workflows, the remote store, and a compile cache for Rust.

## Reference

- [Commands](reference/cli.md): every command, flag, exit status, and JSON field.
- [Configuration and variables](reference/config.md): every file, key, and environment variable.
- [Messages](reference/messages.md): the JSON record that the store keeps for each task.
- [Limits and requirements](reference/limits.md): what urepo needs, what it does not do, and what has no test against live services.

## Internals

- [Architecture](internals/architecture.md): the five crates of urepo, their layers, and the policies that the tests enforce.
- [Testing and simulation](internals/testing.md): the test commands, the test layers, and the deterministic simulator.
- [Releases of urepo](internals/releases.md): the version format of urepo itself, and the steps that tag and publish a new version.

## Examples

[`crates/old-cli/tests/suite/examples.rs`](../crates/old-cli/tests/suite/examples.rs) runs these workspaces with the real `urepo` binary:

- [`examples/tally`](../examples/tally): the three projects of the tutorial, which need only `sh`.
- [`examples/release`](../examples/release): three environments, an automatic first environment, and a release that prepares its checkout, prints a plan, and runs on its own runner.
