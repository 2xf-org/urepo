# urepo-sys

The seam between urepo and the world. Only this crate reads a clock, opens a file, starts a process, opens a network connection, or draws a random number. Every other crate takes `&dyn Sys`.

`Sys` has two worlds plus a forwarding wrapper:

| Type | Module | Role |
| --- | --- | --- |
| `Real` | `urepo_sys::real` | Production OS seam: `std::fs` for files, Tokio for processes, timers, and listeners, reqwest on rustls for HTTP |
| `World` | `urepo_sys::sim` | Deterministic simulator driven by one `u64` seed (behind the `sim` feature, enabled only in dev-dependencies) |
| `Overlay` | `urepo_sys` | Wraps any `&dyn Sys` to override caller variables (`with_variable`) or mark a session non-interactive (`unattended`) |

`crates/policies/tests/implementations.rs` confines `impl Sys` and `impl Child` to this crate.

## The real world

The `urepo` binary entry point is a single call to `real::run`:

```rust
use urepo_sys::real::{self, ExitCode};

fn main() -> ExitCode {
    real::run(async |sys| urepo_cli::main(sys).await)
}
```

Tests that need a real filesystem or subprocess create `Real::new()?` and drive futures with `real.block_on(...)`.

Guarantees provided by `Real` (and checked for file-seam parity against `World` in `tests/suite/conformance.rs`):

- `write_new` writes a temporary file beside the target and hard-links it into place so concurrent writers produce one `Created::New` and one `Created::Existed` without partial writes.
- `copy` copies to a temporary file and renames it into place, cloning on APFS/btrfs/XFS, never hard-linking, and preserving the executable bit.
- `spawn` passes exactly `command.variables` and resolves the program on that `PATH`. On Unix the child leads its own process group and `Child::stop` terminates the group; on Windows `stop` ends the process itself. Dropping a running `Child` stops it.
- Captured output yields chunks through `Child::next` in completion order across stdout and stderr.

## Shared seam utilities

Utilities used by higher crates live here once:

- `Variables` builds subprocess environments: `none` (tasks), `only(names)` (cached queries and git), and `all` (user commands and releases), with `with(name, value)` to add entries and automatic `SYSTEMROOT` propagation on Windows.
- `Command::shell(script, folder)` and `Command::quote` are the single home for `sh -c`.
- `Child::follow(each)` streams chunks into a callback and returns `Exit`; `Child::finish()` collects `stdout`, `stderr`, and `interleaved` into `Finished`.
- `Lines` buffers arbitrary byte chunks into complete lines.
- `replace(sys, path, bytes)` writes files atomically via `<name>.<16 hex>.partial` and cleans up stale partials older than an hour. `place_folder(sys, path, populate)` populates a temporary sibling folder, renames it into place (returning `Created::Existed` if `path` already exists), cleans up on failure, and calls `remove_stale_partials`.
- `Timestamp` parses (`FromStr`) and formats (`Display`, serde) RFC 3339 timestamps with calendar leap-year validation.
- `percent_encode`, `percent_encode_path`, `percent_decode`, and case-insensitive `Request::header` / `Response::header`.

## Loopback HTTP listener

`Sys::serve(port, handler)` binds only `127.0.0.1` and returns `Serving { port, until_dropped }`. `Real` runs a strict HTTP/1.1 listener without spawning tasks (one request per connection, 16 KiB header limit, 10-second header timeout, 400 on malformed requests, 405 on unknown methods, `connection: close`). In `World`, `serve` mounts `handler` at `http://127.0.0.1:<port>/` through the simulated network (port 0 allocates from 49152).

## The simulated world

`src/sim/` splits simulation state into `files.rs`, `timers.rs`, `network.rs`, `processes.rs`, `state.rs`, `machine.rs`, `world.rs`, `bucket.rs`, `listener.rs`, `behaviour.rs`, `faults.rs`, `trace.rs`, `check.rs`, and `split_mix.rs`.

A `World` persists files, clocks, environment variables, process handlers, and mounted HTTP services across runs so a test can kill one run and restart another on the same state.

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

- Process handlers inspect `Invocation` (`script`, `folder`, `variable`, `read`) and return an optional `Behaviour` (output chunks, written files, duration, exit status). Unhandled shell scripts exit 127; other unhandled programs fail to start.
- Mounted HTTP `Service` implementations match the longest URL prefix (`FnMut(&Request, Timestamp) -> Response` implements `Service`). `sim::Bucket` models S3 `GET`/`HEAD`/`PUT` (`If-None-Match: *` -> 412), `DELETE`, and `list-type=2` pagination with per-prefix access-key grants (simulated GitHub lives in `crates/ext/tests/suite/support/github_sim/`).
- `Faults` injects `kill` (`Kill::AtStep(n)` or `Kill::Chance`), `write`, `reply`, and `process` faults from independent PRNG streams so enabling faults does not perturb non-fault ordering.
- `World::trace()` records every `Sys` call, wait completion, and kill (hashing payloads and redacting `TOKEN`/`SECRET`/`PASSWORD`/`KEY` values as `<secret>`). `sim::check` runs `DEFAULT_SEEDS` seeds (200 debug, 1000 release), overridden by `UREPO_SEEDS` or single-seed replay via `UREPO_SEED`.
