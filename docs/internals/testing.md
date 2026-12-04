# Testing and simulation

Most tests run the real `urepo-core` and `urepo-ext` code in `urepo_sys::sim::World`. One `u64` seed controls the simulated clocks, the order in which concurrent tasks finish, process crashes, write faults, and lost HTTP replies. Thus each test run with the same seed gives the same result.

## Verification commands

Run these checks in this order before you merge or hand off a change:

```bash
cargo fmt --all --check
cargo clippy --workspace --all-targets --locked -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked
cargo test --workspace --locked
```

To test one crate during development, use one of these commands:

| Command | Covers |
| --- | --- |
| `cargo test -p urepo-sys` | The real operating system seam, the simulator, the simulated S3 bucket, and the file conformance of `Real` and `World` |
| `cargo test -p urepo-core` | The domain rules, the golden contracts of keys and views, and the simulation invariants over many seeds |
| `cargo test -p urepo-ext` | The built-in and local extensions, the recorded `cargo metadata`, the GitHub replay fixtures, and `github_sim` |
| `cargo test -p urepo-cli` | The exit codes and JSON views of the real `urepo` binary, the examples, and the doc samples |
| `cargo test -p urepo-policies` | The crate layers, the seam isolation, and the doc links |

## Test layers

| Layer | Location | Verifies |
| --- | --- | --- |
| Unit tests | `#[cfg(test)]` in source files | Names, sizes, gates, ignore rules, and canonical hashes |
| Golden contracts | `crates/core/tests/suite/contracts`, `crates/cli/tests/suite/contracts` | Key stability, archive bytes, JSON view schemas, and CLI help text. `UREPO_BLESS=1` updates them |
| Simulation invariants | `sim::check` in `crates/core/tests/suite` and `crates/sys/tests/suite` | The durability of the store, the order of the scheduler, the determinism of keys, and the safety of releases, with injected kills and faults |
| End-to-end CLI | `crates/cli/tests/suite/command` | The exit codes and the JSON output of the real `urepo` binary |
| Policies and docs | `crates/policies/tests/`, `crates/cli/tests/suite/{docs,examples}.rs` | Architecture rules, doc links, valid TOML and JSON doc samples, CLI command coverage, and the examples |

## Deterministic simulation

`urepo_sys::sim::check` runs `DEFAULT_SEEDS` seeds for each invariant test: 200 in debug builds, and 1000 in release builds. `UREPO_SEEDS` sets a different number. `UREPO_SEED` runs one failed seed again and prints its full call trace:

```bash
UREPO_SEED=42 cargo test -p urepo-core --test suite store::invariants -- --nocapture
UREPO_SEEDS=10000 cargo test --release -p urepo-core --test suite key::invariants
```

The simulation tests check these invariants over many seeds:

- Store:
  - A valid record always has both of its blobs.
  - Concurrent writers for one key leave one valid record.
  - `store clean` never deletes a blob that a valid record uses.
- Scheduler:
  - A task runs a maximum of one time in each run, and never before the tasks that it waits for finish.
  - A `current` task always has a record that matches its key.
  - A run that stopped finishes correctly when it starts again.
- Keys:
  - The same declared inputs give the same key on each platform class.
  - A change to any field of the key document changes the key.
- Releases:
  - Only one apply for each project and environment runs at a time.
  - urepo applies only tested, desired commits, and none two times.
  - urepo does not try a failed attempt again for the same request.
  - A commit gets to an environment only when it is live, or was live, in the environment before. A request that waives `after` is the only exception.
  - No release command and no task of `prepare` sees the GitHub token.
  - A release moves only its own project.
  - After the faults stop, each release whose gates pass becomes live.

## Update golden files

When you change a view or a different golden contract on purpose, write the golden files again and read the `git diff`:

```bash
UREPO_BLESS=1 cargo test -p urepo-core --test suite contracts::
```

Use `-p urepo-cli` for the golden files of that crate.
