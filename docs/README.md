# urepo documentation

Start with the tutorial to see tasks, keys, and the store in action, then read the concept page for each area you use.

## Getting started

- [Tutorial](tutorial.md): build and run `tally`, a three-project workspace that needs only `sh`.

## Concepts

- [Workspaces and projects](concepts/workspace.md): the canonical vocabulary, addresses, project discovery, and the graph cache.
- [Tasks, keys, and the store](concepts/tasks.md): inferred and explicit tasks, `after`, key documents, early cutoff, and local and S3 stores.
- [Tools, stacks, and images](concepts/tools-and-stacks.md): pinning Python, Node, uv, pnpm, and bun, `.urepo/urepo.lock`, the `./urepo` script, per-worktree Compose stacks, and images in keys.
- [Releases and contracts](concepts/releases.md): environments, requests and approvals, the five gates, rollout waves, cross-project contracts, and repository checks.
- [Extensions](concepts/extensions.md): built-in extensions (`cargo`, `uv`, `js`, `docker`, `compose`, `github`) and local `.urepo/extensions/` files.

## Guides

- [Continuous integration](guides/ci.md): `check.yml`, one job per runner label, keys per runner platform, store roles and keys, and the bucket's lifecycle rule.
- [Moving from mise](guides/mise.md): one-way migration with `urepo-import mise`.

## Reference

- [Commands](reference/cli.md): every command, global flag, exit status, JSON view, and the full-screen view.
- [Configuration and variables](reference/config.md): all five configuration file formats, every key, and every environment variable.
- [Messages](reference/messages.md): JSON requests and answers for local extensions, plus the store record schema.
- [Limits and requirements](reference/limits.md): platform coverage, operational limits, and what has not been verified against live services.

## Examples

Runnable workspaces checked against the real `urepo` binary in [`crates/cli/tests/suite/examples.rs`](../crates/cli/tests/suite/examples.rs):

- [`examples/tally`](../examples/tally): three `sh`-only projects built in the tutorial.
- [`examples/release`](../examples/release): three environments, rollout waves, a release window, and a contract.

## Internals

- [Architecture](internals/architecture.md): workspace crates, dependency layers, policies, and links to each crate README.
- [Testing and simulation](internals/testing.md): Cargo commands, test layers, deterministic simulation, and invariants.
- [Releases](internals/releases.md): date-based versioning, tag-driven release workflow, crates.io publishing, and prebuilt archives.
