# Policies

Repository architecture, seam, API, and documentation rules enforced as Cargo tests and Clippy lints. Every policy test includes negative unit tests that plant violations and assert detection.

| Source | Command | Enforces |
| --- | --- | --- |
| `layers.toml`, `tests/layers.rs` | `cargo test -p urepo-policies --test layers` | Crate dependency direction: `sys` -> self, `core` -> `sys`, `ext` -> `sys` + `core`, `cli` -> `sys` + `core` + `ext`, `import` -> `sys` + `core` + `ext`, `policies` -> none, and nothing -> `import`. Unclassified crates fail |
| `clippy.toml`, `[workspace.lints]` in root `Cargo.toml` | `cargo clippy --workspace --all-targets --locked -- -D warnings` | Seam disallowed methods/types/macros (`std::fs`, `std::process`, `std::net`, `std::env`, clocks, `std::thread`, stdio/terminal, `getrandom`, `ratatui`/`crossterm` entry points, print macros), `missing_docs`, `unsafe_code = "forbid"`, no `#[allow]` without reason |
| `tests/calls.rs` | `cargo test -p urepo-policies --test calls` | Manifest & exemption seam rules: no runtime/HTTP/random crates in `core`/`ext`/`import`/`cli`, no terminal crates in `core`/`ext`/`import`, `anyhow` CLI-only, `urepo-sys/sim` dev-only, no `disallowed_*` or blanket suppressions (including `cfg_attr`) in `core`/`ext`, and `#[expect(clippy::disallowed_methods)]` in `cli` and `import` restricted to their 6 stdio/terminal files |
| `tests/implementations.rs` | `cargo test -p urepo-policies --test implementations` | Only `urepo-sys` implements `Sys` and `Child` |
| `crates/{core,ext,cli,import}/modules.toml`, `tests/modules.rs` | `cargo test -p urepo-policies --test modules` | Internal module DAGs for `core` (9 layers), `ext` (3 layers), `cli` (6 layers), and `import` (4 layers): every edge points down a layer, no unused `may_use`, no stale `[[module]]`, and ratcheted exceptions |
| `homes.toml`, `tests/homes.rs` | `cargo test -p urepo-policies --test homes` | Single home per mechanism: `atomic replace` (`crates/sys/src/replace.rs`, zero exemptions), `.urepo/local`, starting `sh`, starting `git` (`crates/core/src/git/process.rs`), and environment variable names (`UREPO_`, `GITHUB_`, `GH_`, `AWS_`) |
| `api/*.txt`, `api/urepo-core/*.txt`, `tests/api.rs` | `cargo test -p urepo-policies --test api` | Committed public API snapshots for `sys`, `core` (per-module), `ext`, and `import`; production vs `#[cfg(test)]` usage tables (`urepo-{sys,core,ext}-usage.txt`); and the command `*View` contract of `core` and `import` (`Serialize`, `pub v: u32` first, `Exits`) |
| `tests/docs.rs` | `cargo test -p urepo-policies --test docs` | Across every Markdown file outside `.claude`, `target`, and `.git`: every relative link resolves, every `#anchor` matches a heading, and zero em/en dashes appear |
| rustfmt defaults | `cargo fmt --all --check` | Standard 100-column formatting |

## Seam exceptions

`crates/sys` is the seam and `crates/policies` reads repository files and runs `cargo metadata`; both allow Clippy's `disallowed_*` lints at crate root with reasons, as do integration tests that need real disks or binaries. `crates/cli` uses `#[expect(clippy::disallowed_methods, reason = "...")]` solely in its five stdio/terminal files (`lib.rs`, `progress.rs`, `stack.rs`, `screen/session.rs`, `screen/terminal_keys.rs`), and `crates/import` solely in `command.rs`. `crates/core` and `crates/ext` carry zero exceptions.

## Updating API snapshots

When intentionally changing a public library interface or consumer usage, regenerate the committed snapshots and review the diff:

```bash
UREPO_BLESS=1 cargo test -p urepo-policies --test api --locked
```

`Usage::names_in_crate` inspects pre-parsed crate ASTs via `Crate::read`, attributing `#[cfg(test)]` modules, items, and test-only files to `tests` so production usage tables report only production callers.

## Library interface

- `Metadata::read()`: runs `cargo metadata --no-deps` and returns workspace packages and root.
- `Layers::parse(text)` / `Layers::violations(root, packages)`.
- `Crate::read(name, src)` / `Crate::from_texts(name, files)`: parses every module reached from `lib.rs` with `test_only` tracking.
- `Modules::parse(text)` / `Modules::edges(krate)` / `Modules::violations(krate)`.
- `Homes::parse(text)` / `Mechanism::sites(crates)` / `Homes::violations(crates)`.
- `Api::of(krate)` / `Api::text()`, `Usage::names_in` / `names_in_split` / `names_in_crate` / `Usage::of` / `Usage::text()`, `Committed::check` / `Committed::blessing()`.
- `Page::read(path)` / `Page::broken_links(root)` and `Tree::files` / `Tree::read`.

External dependencies: `serde`, `serde_json`, `toml_edit`, `syn`, `quote`, and `tempfile` (dev).
