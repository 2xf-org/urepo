# Policies

Repository rules that run as Cargo tests and Clippy lints. Each policy test also plants a violation and checks that it is reported.

| Source | Command | Enforces |
| --- | --- | --- |
| `layers.toml`, `tests/layers.rs` | `cargo test -p urepo-policies --test layers` | Crate dependency direction: `sys` uses itself, `core` uses `sys`, `ext` uses `sys` and `core`, `cli` and `import` use `sys`, `core` and `ext`, `policies` uses none, and nothing uses `import`. A crate outside every group fails |
| `clippy.toml`, `[workspace.lints]` in the root `Cargo.toml` | `cargo clippy --workspace --all-targets --locked -- -D warnings` | The seam's disallowed methods, types and macros (`std::fs`, `std::process`, `std::net`, `std::env`, clocks, `std::thread`, standard streams, `getrandom`, print macros), `missing_docs`, `unsafe_code = "forbid"`, and no `#[allow]` without a reason |
| `tests/calls.rs` | `cargo test -p urepo-policies --test calls` | Manifest and exemption rules: no runtime, HTTP or random crates in `core`, `ext`, `import` or `cli`, no terminal crates outside `cli`, `anyhow` only in `cli`, `urepo-sys/sim` only as a dev-dependency, no `disallowed_*` or blanket suppressions (including `cfg_attr`) in `core` or `ext`, and `#[expect(clippy::disallowed_methods)]` in `cli` and `import` only in the files that write standard streams |
| `tests/implementations.rs` | `cargo test -p urepo-policies --test implementations` | Only `urepo-sys` implements `Sys` and `Child` |
| `tests/docs.rs` | `cargo test -p urepo-policies --test docs` | In every Markdown file outside `.claude`, `target` and `.git`, every relative link leads to a file and every `#anchor` matches a heading |
| rustfmt defaults | `cargo fmt --all --check` | Standard 100-column formatting |

## Seam exceptions

`crates/sys` is the seam, and `crates/policies` reads repository files and runs `cargo metadata`. Both allow Clippy's `disallowed_*` lints at the crate root with reasons, as do integration tests that need real disks or binaries. `crates/cli` and `crates/import` use `#[expect(clippy::disallowed_methods, reason = "...")]` only in the files `tests/calls.rs` lists. `crates/core` and `crates/ext` carry no exceptions.

## Library interface

- `Metadata::read()` runs `cargo metadata --no-deps` and returns the workspace packages and root.
- `Layers::parse(text)` and `Layers::violations(root, packages)`.
- `Page::read(path)` and `Page::broken_links(root)`.
- `Tree::files(dir, extension, skipped)` and `Tree::read(path)`.

External dependencies: `serde`, `serde_json`, `toml_edit`, and, for the tests, `syn` and `tempfile`.
