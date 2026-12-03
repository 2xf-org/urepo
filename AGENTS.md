# urepo

urepo is one Rust binary that runs cached tasks across a repository, locks its tools, starts per-worktree Docker Compose stacks, and reconciles gated GitHub releases. [The documentation](docs/README.md) describes every concept, command, and configuration key.

`crates/` holds six crates: `sys` (the seam to the world), `core` (every domain rule), and `ext` (built-in and local extensions) are libraries; `cli` is the `urepo` command; `import` is the `urepo-import` command, which translates another runner's configuration once; and `policies` enforces repository rules as tests. urepo replaces external task runners and tool managers, so this repository has no `mise.toml` and no other runner.

## Rules

- Rust follows [`google-rust-style`](.claude/skills/google-rust-style/SKILL.md), including its recorded decisions. Code comments follow [`antislop-code`](.claude/skills/antislop-code/SKILL.md), and docs follow [`antislop-copywriting`](.claude/skills/antislop-copywriting/SKILL.md).
- urepo uses nine words: workspace, project, task, store, tool, stack, environment, release, and extension, plus instance and contract for releases. Every command, configuration key, message, type, and doc uses these words and no synonym.
- Only `urepo-sys` reads a clock, opens a file, starts a process, opens a network connection, or draws a random number. Every other crate takes `&dyn Sys` and never uses `std::fs`, `std::process`, `std::net`, `std::time::SystemTime`, `std::time::Instant`, `std::env`, Tokio, or a random source. Clippy's `disallowed_*` lists in `clippy.toml`, `crates/policies/tests/calls.rs`, and `crates/policies/tests/implementations.rs` enforce this seam.
- Dependencies follow [`crates/policies/layers.toml`](crates/policies/layers.toml): `core` uses `sys`, `ext` uses `sys` and `core`, and `cli` and `import` use all three. Internal module layering follows `modules.toml` in `crates/core`, `crates/ext`, `crates/cli`, and `crates/import`. Mechanism homes follow [`crates/policies/homes.toml`](crates/policies/homes.toml). Rules live in `core`; `cli` parses arguments, calls `core`, and renders what it returns.
- Every command returns one view, a `Serialize` struct with `pub v: u32` first and an `Exits` impl. Text, `--json`, and the full-screen view render that same value. `crates/policies/tests/api.rs` guards public APIs, usage tables, and this view contract.
- Concurrent work in `core` is futures polled together, never spawned tasks, so the simulator controls execution order. Behaviour of the store, scheduler, keys, or releases ships with a simulation test checking its invariant over many seeds.
- `unsafe` is forbidden. Libraries return `thiserror` errors; only `urepo-cli` uses `anyhow`.
- Use the simplest complete implementation. Reuse existing dependencies before adding new ones, and delete replaced code paths instead of keeping fallbacks. Modules and functions exist only when used and tested; planned work never lives in code as a placeholder.
- Docs and comments describe current behaviour; history and rationale belong in commit messages. Any rule change updates its page in `docs/`.

## Workflow

- Until the first release, `main` is one commit, and each change is squashed into it. From that release on, `main` takes changes only through pull requests merged as one squashed commit, with the pull request title written as the commit subject for release notes.
- Before handing off, run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked`, and the manual searches in the style skill's "Reviewing or auditing code" section. Report the checks you actually ran.

<!-- antislop:start -->
## antislop
For copy or code comments work, read `.claude/skills/antislop/SKILL.md` (core) and then the skill for the task:
- Copy & text: `.claude/skills/antislop-copywriting/SKILL.md`
- Code comments: `.claude/skills/antislop-code/SKILL.md`
Before starting, follow the core's "Two Usage Modes" section in strict order: explicit session instruction first, then global preference, then ask. A session instruction always wins. For a resolved mode, say `antislop active: <mode> (session override).` or `antislop active: <mode> (global preference).` once before presenting findings or making edits, using the actual mode and source. Acknowledging the user's request without naming the source does not replace this notice.
Only an explicit choice of antislop during or after selects a session mode. A request to review, audit, or avoid file edits does not select a mode; read the global preference in that case. Another skill's mode does not select antislop's mode.
If the mode is unresolved, ask during/after and end the response; wait for the answer before any review, planning, or concept. For read-only tasks, put the active-mode notice only at the start of the final answer, never in progress messages. For editing tasks, announce before the first edit and omit it from the final answer.
To update antislop later: download `antislop.md` again, or run `npx antislop-ai --update` if it was installed as skill folders.
<!-- antislop:end -->
