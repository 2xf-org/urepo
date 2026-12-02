# urepo

`urepo-cli` implements the `urepo` command. It parses arguments, wires `urepo-ext` into `urepo-core`, calls one core entry function per action, and renders the returned view as text, `--json`, the full-screen terminal view, or `urepo ui`. It holds no domain rules.

The crate exports only `pub async fn main(sys: &dyn Sys) -> ExitCode`. Internal modules follow the 6-layer DAG in [`modules.toml`](modules.toml) with zero exceptions, enforced by `crates/policies/tests/modules.rs`.

## Command shape and global flags

```text
urepo <group> <action> [target] [flags] [-- arguments]
```

Groups: `task`, `stack`, `project`, `tool`, `release`, `store`, `config`, and `ci`, plus `ui` and the two shortcuts `urepo run` (`urepo task run`) and `urepo up` (`urepo stack up`). Global flags (`--json`, `--dry-run`, `-C <folder>`, `--quiet`, `--yes`) work before or after any action.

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
| 3 | `ci`, `config`, `project`, `release`, `stack`, `store`, `task`, `tool`, `panes` | One module per command group (no cross-group imports), plus `panes/` (`Document`, `TaskRow`, `Recorder`, `Pane`, `load`) |
| 4 | `screen`, `ui` | Full-screen terminal view (`ratatui`/`crossterm`) and read-only HTTP server (`urepo ui` + `page.html`) |
| 5 | `cli` | Clap argument tree and top-level dispatch |

`crates/policies/tests/calls.rs` confines `#[expect(clippy::disallowed_methods)]` to the six stdio/terminal files (`lib.rs`, `progress.rs`, `stack.rs`, `screen/session.rs`, `screen/terminal_keys.rs`, `ui/serve.rs`).

## Adding a command group

1. Create `src/<group>.rs` with `Arguments`, `Action`, `pub(crate) async fn run(arguments: Arguments, context: &Context<'_>) -> anyhow::Result<Report>`, and `impl View` for each view.
2. Call one `urepo-core` entry function, pass the view to `context.report(&view)` (or `context.report_with_text`), and let `urepo_core::Error` propagate with `?` so its exit status stays intact. Use `Table` for columns and `context.confirmation()` for destructive prompts.
3. Register the module in `src/cli.rs`, `src/lib.rs`, and `crates/cli/modules.toml`.
4. Add command integration tests under `tests/suite/command/<group>.rs` and document the new commands in `docs/reference/cli.md` (verified by `tests/suite/docs.rs`).

## The views (`urepo` and `urepo ui`)

Both the terminal view (`urepo` with no arguments on a terminal; non-terminal prints help and exits 2) and `urepo ui` share `panes::Document`, which holds `TaskStatusEntry` rows from `urepo task list`, live output from `Recorder` (ANSI-stripped, up to 2000 lines per task), run status, and `ReleaseStatusView` from `urepo release status`. Neither computes staleness or gates on its own.

- The full-screen terminal view (`src/screen/`) uses `keys.rs` for pure state transitions (`up`/`down`/`k`/`j`, `enter`/`r`, `a`, `tab`, `q`/`esc`/`Ctrl-C`), `draw.rs` for rendering the three panes with clamped viewport scrolling, and `session.rs` to poll keyboard events, task runs, release status loads, and redraw ticks together while running tasks under `urepo_sys::Overlay::unattended`.
- The browser view (`src/ui/`) serves `GET /` (`page.html`) and `GET /document.json` on `127.0.0.1` (printing its address or `--json` `{v, url, port}` unless `--quiet`), rejects non-`GET` (405) and non-local `Host` headers (403), and refreshes task states every 2 seconds and release status every 60 seconds.
- Acceptance tests in `src/acceptance.rs` verify that both views render a running task, its output, and release status from the same JSON document.
