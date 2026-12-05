# urepo

`urepo-cli` is the `urepo` command. It parses the arguments, connects `urepo-ext` to `urepo-core`, and calls one entry function of the core for each action. Then it shows the returned view as text or as `--json`. It holds no domain rules. [Commands](../../docs/reference/cli.md) lists each command for users.

The crate exports only `pub async fn main(sys: &dyn Sys) -> ExitCode`.

## Command form and global flags

```text
urepo <group> <action> [target] [flags] [-- arguments]
```

- The groups are `task`, `stack`, `project`, `tool`, `release`, `store`, `config`, and `ci`.
- The top-level commands are `install`, `exec` (`x`), `activate`, and the two short forms `urepo run` (`urepo task run`) and `urepo up` (`urepo stack up`).
- The global flags `--json` and `-C <folder>` work before or after any action.
- `--dry-run` and `--yes` belong to the commands that change something or can ask.
- `urepo` without a command prints its help and exits with status 0.

| Exit status | Source |
| --- | --- |
| 0 | Success (`Exit::SUCCESS`) |
| 1 | A failed or blocked task (`Exit::TASK_FAILED`, from the `Exits` of the view) |
| 2 | Arguments or configuration that are not valid (`Exit::INVALID`) |
| 3 | A held release (`Exit::from(ExitStatus::Held)`, from the `Exits` of the view) |
| 4 | An internal, subprocess, or network error (`Exit::FAILED`) |

`cli::exit::Exit` wraps `urepo_old_core::ExitStatus`. `Exit::of_program(u8)` gives the status for `urepo exec`, and `Exit::word()` formats the status labels.

## Internal layout

| Layer | Modules | Role |
| --- | --- | --- |
| 0 | `exit`, `flags`, `names`, `table`, `capabilities` | Exit codes, global flags, inline name formats, column alignment, and the lazy `ReleaseCapabilities` (`Github`, `Repository`, `TrustedRecords`, and an optional `Scheduler`) |
| 1 | `context`, `view` | `Context`, which wraps the flags and a `Session` (`graph`, `scheduler`, `stacks`, `report`, `report_with_text`), and `View`, `Report`, and `Refused` |
| 2 | `progress`, `release_view` | `LineWriter<K>` (with `Destination::{Stdout, Stderr, Silent}`), which `Progress` uses, and the shared views of releases (`ReleaseStatusView`, `ReleasePlanView`) |
| 3 | `ci`, `config`, `project`, `release`, `stack`, `store`, `task`, `tool` | One module for each command group, with no imports between groups |
| 4 | `cli` | The clap argument tree and the top-level dispatch |

`crates/policies/tests/calls.rs` allows `#[expect(clippy::disallowed_methods)]` only in the three files that write standard streams: `lib.rs`, `progress.rs`, and `stack.rs`.

## Add a command group

1. Make `src/<group>.rs` with `Arguments`, `Action`, `pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report>`, and an `impl View` for each view.
2. Call one entry function of `urepo-core`, and give the view to `context.report(&view)` or `context.report_with_text`. Let `urepo_old_core::Error` go up with `?`, so that its exit status stays the same.
3. Use `Table` for columns. Take `DryRunFlag` or `YesFlag` (`src/flags.rs`) when the command changes something or can ask.
4. Register the module in `src/cli.rs` and `src/lib.rs`.
5. Add integration tests in `tests/suite/command/<group>.rs`.
6. Document the new commands in `docs/reference/cli.md`. `tests/suite/docs.rs` checks that each command is there.
