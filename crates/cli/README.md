# urepo

`urepo-cli` implements the `urepo` command. It parses arguments, wires `urepo-ext` into `urepo-core`, calls one core entry function per action, and renders the returned view as text or `--json`. `urepo` with no command prints its help and exits 0. It holds no domain rules.

The crate exports only `pub async fn main(sys: &dyn Sys) -> ExitCode`. Internal modules follow the 6-layer DAG in [`modules.toml`](modules.toml) with zero exceptions, enforced by `crates/policies/tests/modules.rs`.

## Command shape and global flags

```text
urepo <group> <action> [target] [flags] [-- arguments]
```

Groups: `task`, `stack`, `project`, `tool`, `release`, `store`, `config`, and `ci`, plus the two shortcuts `urepo run` (`urepo task run`) and `urepo up` (`urepo stack up`). Global flags (`--json`, `-C <folder>`) work before or after any action; `--dry-run` and `--yes` belong to the commands that change something or may ask.

| Exit status | Source |
| --- | --- |
| 0 | Success (`Exit::SUCCESS`) |
| 1 | Failed or blocked task (`Exit::TASK_FAILED`, from view `Exits`) |
| 2 | Invalid arguments or configuration (`Exit::INVALID`) |
| 3 | Held release (`Exit::from(ExitStatus::Held)`, from view `Exits`) |
| 4 | Internal, subprocess, or network error (`Exit::FAILED`) |

`cli::exit::Exit` wraps `urepo_core::ExitStatus` alongside `Exit::of_program(u8)` for `urepo tool run`, and `Exit::word()` formats status labels.

## Internal layout

| Layer | Modules | Role |
| --- | --- | --- |
| 0 | `exit`, `flags`, `names`, `table`, `capabilities` | Exit codes, global flags, inline name formatting, column alignment, and lazy `ReleaseCapabilities` (`Github`, `Repository`, `TrustedRecords`, optional `Scheduler`) |
| 1 | `context`, `view` | `Context` wrapping flags + `Session` (`dry_run`, `confirmation`, `stacks`, `report`, `report_with_text`), and `View` / `Report` / `Refused` |
| 2 | `progress`, `release_view` | Shared `LineWriter<K>` (with `Destination::{Stdout, Stderr, Silent}`) used by `Progress` and `stack::Prefixed`, plus shared release view rendering (`ReleaseStatusView`, `ReleasePlanView`) |
| 3 | `ci`, `config`, `project`, `release`, `stack`, `store`, `task`, `tool` | One module per command group (no cross-group imports) |
| 4 | `cli` | Clap argument tree and top-level dispatch |

`crates/policies/tests/calls.rs` confines `#[expect(clippy::disallowed_methods)]` to the three stdio files (`lib.rs`, `progress.rs`, `stack.rs`).

## Adding a command group

1. Create `src/<group>.rs` with `Arguments`, `Action`, `pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report>`, and `impl View` for each view.
2. Call one `urepo-core` entry function, pass the view to `context.report(&view)` (or `context.report_with_text`), and let `urepo_core::Error` propagate with `?` so its exit status stays intact. Use `Table` for columns and `context.confirmation()` for destructive prompts.
3. Register the module in `src/cli.rs`, `src/lib.rs`, and `crates/cli/modules.toml`.
4. Add command integration tests under `tests/suite/command/<group>.rs` and document the new commands in `docs/reference/cli.md` (verified by `tests/suite/docs.rs`).
