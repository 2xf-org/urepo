# Policies

The rules of the repository, as Cargo tests and Clippy lints. Each policy test also plants a violation and makes sure that the test reports it.

| Source | Command | Enforces |
| --- | --- | --- |
| `layers.toml`, `tests/layers.rs` | `cargo test -p urepo-policies --test layers` | The direction of crate dependencies: `sys` uses itself, `api` uses `sys`, `core` and each extension in `crates/ext` use `sys` and `api`, `cli` uses `sys`, `api`, `core`, and the extensions, and `policies` uses none. The old packages use only each other and `sys`. A crate outside all groups fails |
| `clippy.toml`, `[workspace.lints]` in the root `Cargo.toml` | `cargo clippy --workspace --all-targets --locked -- -D warnings` | The disallowed methods, types, and macros of the seam: `std::fs`, `std::process`, `std::net`, `std::env`, clocks, `std::thread`, standard streams, `getrandom`, and print macros. Also `missing_docs`, `unsafe_code = "forbid"`, and no `#[allow]` without a reason |
| `tests/calls.rs` | `cargo test -p urepo-policies --test calls` | Manifest and exemption rules: no runtime, HTTP, or random crates outside `sys`. `anyhow` only in the commands. `urepo-sys/sim` only as a dev-dependency. No `disallowed_*` or blanket suppressions, also in `cfg_attr`, in `api`, `core`, the extensions, or the old libraries. `#[expect(clippy::disallowed_methods)]` in a command only in the files that write standard streams |
| `tests/implementations.rs` | `cargo test -p urepo-policies --test implementations` | Only `urepo-sys` implements `Sys` and `Child` |
| `tests/docs.rs` | `cargo test -p urepo-policies --test docs` | In each Markdown file outside `.claude`, `target`, and `.git`, each relative link goes to a file, and each `#anchor` matches a heading. In `README.md` and `docs/`, each `text` block that starts with `$ ` is a golden file of `crates/cli/tests/contract/golden`, and the prose has no word of the old design, no inside word, no dash, and no contraction |
| rustfmt defaults | `cargo fmt --all --check` | The standard format, with 100 columns |

## Seam exceptions

`crates/sys` is the seam. `crates/policies` reads repository files and runs `cargo metadata`. Both crates allow the `disallowed_*` lints of Clippy at the crate root, with reasons. Integration tests that need real disks or binaries do the same.

- `crates/cli` uses `#[expect(clippy::disallowed_methods, reason = "...")]` only in the files that `tests/calls.rs` lists.
- `crates/api`, `crates/core`, and `crates/ext` have no exceptions.

## Library interface

- `Metadata::read()` runs `cargo metadata --no-deps` and returns the workspace packages and the root.
- `Layers::parse(text)` and `Layers::violations(root, packages)`.
- `Page::read(path)`, `Page::broken_links(root)`, `Page::blocks(language)`, and `Page::words()`.
- `Tree::files(dir, extension, skipped)` and `Tree::read(path)`.

External dependencies: `serde`, `serde_json`, `toml_edit`, and, for the tests, `syn` and `tempfile`.
