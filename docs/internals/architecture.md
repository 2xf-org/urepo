# Architecture

urepo is a Cargo workspace of five crates. Each crate depends only on the crates of lower layers, and tests in `urepo-policies` enforce these layers.

## Crates

| Crate | Path | Depends on | Role |
| --- | --- | --- | --- |
| [`urepo-sys`](../../crates/sys/README.md) | `crates/sys` | external crates for the operating system, the network, and async | The seam to the world: `Sys`, `Real`, the deterministic `sim::World`, `Overlay`, and the atomic `replace` |
| [`urepo-core`](../../crates/old-core/README.md) | `crates/core` | `urepo-sys` | Each domain rule: configuration, graph, keys, store, scheduler, tools, stacks, releases, CI, checks, and init |
| [`urepo-ext`](../../crates/old-ext/README.md) | `crates/ext` | `urepo-sys`, `urepo-core` | The built-in extensions (`cargo`, `uv`, `js`, `pulumi`), the runner of local extensions, and the Docker Compose and GitHub drivers |
| [`urepo-cli`](../../crates/old-cli/README.md) | `crates/cli` | `urepo-sys`, `urepo-core`, `urepo-ext` | The `urepo` binary, the clap parser, and the text and JSON views |
| [`urepo-policies`](../../crates/policies/README.md) | `crates/policies` | none of the above | Checks of the crate layers, the seam, and the doc links |

## Invariants

- Only `urepo-sys` reads a clock, opens a file, starts a process, opens a network socket, or makes a random number. Each other crate takes `&dyn Sys`.
- Concurrent work in `urepo-core` polls futures together (`futures::future::join_all` or `try_join_all`) and never spawns tasks. Thus the deterministic simulator controls the order of the work.
- Each command in `urepo-core` returns one `Serialize` view struct, with `pub v: u32` first and an `Exits` impl. The text output and `--json` show the same value.
- `unsafe` is forbidden in the whole workspace (`unsafe_code = "forbid"`). Libraries return typed `thiserror` errors. Only `urepo-cli` uses `anyhow`.

## Enforced policies

| Policy file | Test | Enforces |
| --- | --- | --- |
| [`crates/policies/layers.toml`](../../crates/policies/layers.toml) | `layers` | The direction of the dependencies between crates |
| [`clippy.toml`](../../clippy.toml), `tests/calls.rs`, `tests/implementations.rs` | `calls`, `implementations`, Clippy | The isolation of the operating system seam, and the ownership of `Sys` and `Child` |
| `crates/policies/tests/docs.rs`, `crates/cli/tests/suite/docs.rs` | `docs` | Relative links, anchors, TOML and JSON samples that parse, and help coverage of the commands |
