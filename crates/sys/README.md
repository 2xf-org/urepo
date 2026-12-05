# urepo-sys

The seam between urepo and the world. Only this crate reads a clock, opens a file, starts a process, opens a network connection, or makes a random number. Each other crate takes `&dyn Sys`.

`Sys` has two worlds and one wrapper:

| Type | Module | Role |
| --- | --- | --- |
| `Real` | `urepo_sys::real` | The production seam to the operating system: `std::fs` for files, Tokio for processes and timers, and reqwest on rustls for HTTP |
| `World` | `urepo_sys::sim` | The deterministic simulator, which one `u64` seed controls. It is behind the `sim` feature, which only dev-dependencies turn on |
| `Overlay` | `urepo_sys` | Wraps any `&dyn Sys` to replace caller variables (`with_variable`) |

`crates/policies/tests/implementations.rs` keeps `impl Sys` and `impl Child` in this crate.

## The real world

The entry point of the `urepo` binary is one call to `real::run`:

```rust
use urepo_sys::real::{self, ExitCode};

fn main() -> ExitCode {
    real::run(async |sys| urepo_cli::main(sys).await)
}
```

A test that needs a real file system or subprocess makes `Real::new()?` and drives futures with `real.block_on(...)`.

`Real` gives these guarantees. `tests/suite/conformance.rs` checks that the file seam of `World` gives the same results:

- `write_new` writes a temporary file beside the target, and hard-links it into place. Thus concurrent writers give one `Created::New` and one `Created::Existed`, and no partial writes.
- `copy` copies to a temporary file and renames it into place. It clones on APFS, btrfs, and XFS. It never hard-links, and it keeps the executable bit.
- `spawn` gives the child exactly `command.variables`, and finds the program on that `PATH`.
  - On Unix, the child leads its own process group, and `Child::stop` stops the group.
  - On Windows, `stop` stops the process itself.
  - When a running `Child` is dropped, it stops.
- `Child::next` gives the chunks of captured output from stdout and stderr in the order in which they complete.
- `real::run` calls `Real::follow_signals`, which takes control of `SIGINT` and `SIGTERM` (Ctrl-C and Ctrl-Break on Windows).
  - `Sys::signal` completes when a signal arrives, so the scheduler stops its running tasks.
  - When the command still waits for something else, `real::run` drops it. This stops its processes, and the program exits with status 130 or 143.
  - A second signal stops the process immediately.
  - `Real::new` alone does not change the signals, so tests keep the default behaviour.

## Shared seam utilities

The higher crates use these utilities, which are only in this crate:

- `Variables` makes the environments of subprocesses: `none` (tasks), `only(names)` (cached queries and git), and `all` (the commands of a person and of a deploy). `with(name, value)` adds entries. On Windows, each subprocess also gets `SYSTEMROOT`.
- `Command::shell(script, folder)` and `Command::quote` are the only place for `sh -c`.
- `Child::follow(each)` sends chunks to a callback and returns `Exit`. `Child::finish()` collects `stdout`, `stderr`, and `interleaved` into `Finished`.
- `Lines` collects byte chunks into complete lines.
- `replace(sys, path, bytes)` writes a file atomically through `<name>.<16 hex>.partial`. It deletes stale partial files that are older than one hour.
- `place_folder(sys, path, populate)` fills a temporary sibling folder and renames it into place. It returns `Created::Existed` when `path` already exists, cleans up on failure, and calls `remove_left_partials`.
- `Timestamp` parses (`FromStr`) and formats (`Display`, serde) RFC 3339 timestamps, and validates leap years.
- `percent_encode`, `percent_encode_path`, `percent_decode`, and the case-insensitive `Request::header` and `Response::header`.

## The simulated world

`src/sim/` divides the simulation state into `files.rs`, `timers.rs`, `network.rs`, `processes.rs`, `signals.rs`, `state.rs`, `machine.rs`, `world.rs`, `bucket.rs`, `behaviour.rs`, `faults.rs`, `trace.rs`, `check.rs`, and `split_mix.rs`.

A `World` keeps files, clocks, environment variables, process handlers, and mounted HTTP services from one run to the next. Thus a test can kill one run and start a new run on the same state.

```rust
use urepo_sys::sim::{Behaviour, Bucket, Outcome, World};

let mut world = World::new(seed);
world.files_mut().write("/work/urepo.toml", "[project]\n");
world.process(|invocation| {
    (invocation.script() == Some("cargo test -p core"))
        .then(|| Behaviour::exit(0).stdout("ok\n").writes("target/report", "passed"))
});
world.serve("https://bucket.test/", Bucket::new("https://bucket.test"));

let outcome = world.run(async |sys| task::run(sys, "packages/core:test").await);
assert!(matches!(outcome, Outcome::Finished(Ok(_))));
```

- A process handler reads the `Invocation` (`script`, `folder`, `variable`, `read`) and returns an optional `Behaviour`: output chunks, written files, duration, and exit status. A shell script without a handler exits with status 127. A different program without a handler fails to start.
- A mounted HTTP `Service` matches the longest URL prefix. `FnMut(&Request, Timestamp) -> Response` implements `Service`.
- `sim::Bucket` models S3 `GET`, `HEAD`, `PUT` (`If-None-Match: *` gives 412), `DELETE`, and `list-type=2` pages, with access-key grants for each prefix. The simulated GitHub is in `crates/ext/tests/suite/support/github_sim/`.
- `World::signal_after(after, signal)` sends a signal to the next run after `after` passes in it. A run that waits for it with `Sys::signal` gets it. A run that does not wait for it is killed, as a real signal stops a process.
- `Faults` injects `kill` (`Kill::AtStep(n)` or `Kill::Chance`), `write`, `reply`, and `process` faults from independent PRNG streams. Thus faults do not change the order of the other events.
- `World::trace()` records each `Sys` call, each completed wait, and each kill. It hashes payloads, and writes `<secret>` for the values of `TOKEN`, `SECRET`, `PASSWORD`, and `KEY`.
- `sim::check` runs `DEFAULT_SEEDS` seeds: 200 in debug builds and 1000 in release builds. `UREPO_SEEDS` sets a different number, and `UREPO_SEED` runs one seed again.
