# urepo-core

`urepo-core` holds every domain rule of urepo: configuration, project and task graphs, key hashing, local and remote stores, scheduling, tools, stacks, releases, CI workflows, checks, workspace initialization, and mise import. It depends only on `urepo-sys` and never names Tokio.

## Layers and modules

[`modules.toml`](modules.toml) defines 9 layers across all 19 top-level modules, enforced by `crates/policies/tests/modules.rs`. `lib.rs` declares the modules and exports `Error`, `ExitStatus`, `Exits`, and `Fault`. Every folder's `mod.rs` contains only `mod` declarations and re-exports, and folders past ten files split into private sub-folders.

| Module | Layer | Holds |
| --- | --- | --- |
| `model/` | 0 | Pure domain values (`names/`, `values/` including `DryRun`, `workspace/`, `relative_path`, `words`) |
| `machine_state.rs` | 0 | Single home for `.urepo/local` workspace state paths |
| `ignore/` | 0 | `globset`-backed `.gitignore` engine (`IgnoreRules`, `EntryKind`), public for `urepo-ext` |
| `actions/` | 0 | GitHub Actions environment variables (`environment.rs`) and generated workflow templates (`workflows.rs`) |
| `config/` | 1 | Raw TOML files (`files/` including `lock_file.rs`, `tables/`), loading, diagnostics, and cross-file checks |
| `git/` | 1 | Single git runner (`Repository`, `Tracked`, `CommitTree`, `GitError`) |
| `extension/` | 2 | `Extension` trait, JSON messages (`Request` and 7 answers), `Registry`, `ExtensionCatalog` |
| `key/` | 2 | Key documents, streaming canonical JSON and BLAKE3, `InputFiles`, short-lived `InputCache`, and tool pins |
| `graph/` | 3 | Workspace discovery and cache (`discovery/`), graph assembly (`build.rs`, `graph.rs`), topological ordering, and `config show` / `project list` / `project show` / `task graph` views |
| `tool/` | 3 | Bundled `OnceLock`-cached `Catalog`, single-pass `Archive` unpacking, lock writer, `./urepo` script/pin, `Toolbox`, and `tool install` / `list` / `shell` views |
| `store/` | 3 | `records/`, `local/`, `remote/` (`Remote::objects(...) -> impl Objects + '_`), `layers.rs`, `WorkspaceStore`, and `store status` / `clean` views |
| `stack/` | 4 | `Stacks`, `StackDriver`, worktree port leases (`ports/`), and `stack up` / `down` / `status` / `logs` views |
| `run/` | 5 | `Scheduler` (`Scheduler::new`, `graph()`), concurrent `walk.rs`, `survey.rs`, `keys/`, `execution/`, and `task run` / `why` / `list` / `ci canary` views |
| `session/` | 6 | `Session`: opens a workspace once and builds `configuration`, `registry`, `graph`, `toolbox`, `store`, `scheduler`, and `stacks` lazily |
| `release/` | 7 | `capabilities/`, `gates/`, `reconciler/`, `contracts/` (including caching `JointPlanner`), and `release status` / `plan` / `request` / `list` / `ci request` / `ci apply` views |
| `check/` | 7 | `config check`: `configuration/`, `conditions/` (GitHub release conditions), and `github/` (`Conditions`, `ProjectChecks`) |
| `init/` | 7 | `config init` (`init::workspace`, `init::default_files`) |
| `import/` | 7 | `config import mise` (`import::mise`, `import::mise_workspace`) |
| `ci/` | 8 | `jobs/` (`ci jobs`, `ci run`, contract jobs), `result/` (`ci result`), `CiStore`, and `TrustedRecords` |

`config` holds files as written (absent keys remain `None`); `graph` merges defaults and extension inferences into `model`.

## Conventions

- Import types unqualified and call entry functions through their module (`release::plan(...)`, `ci::jobs(...)`, `check::workspace(...)`, `init::workspace(...)`, `import::mise(...)`, `tool::install(...)`).
- `Session::open(sys, folder, catalog, outside)` owns lazy workspace stages. Entry functions in layers 7 and 8 accept `&Session` plus any capability traits defined above `session`.
- Functions touching the world take `&dyn Sys` (or `&Session`). Parsers are pure. Async work polls futures together without spawning.
- Every command returns a `<Group><Action>View` struct with `Serialize`, `pub v: u32` first, public fields, and `Exits`. Mutations take `DryRun` and expose `pub dry_run: DryRun` (serialized as a boolean).
- External integrations travel through core traits (`Extension`, `StackDriver`, `GitHub`, `History`, `Conditions`, `ProjectChecks`, `PullRequestComment`) implemented in `urepo-ext` (and `core::git::Repository` for `History`).
- Entry functions return `urepo_core::Error`. Module error types implement `Fault` (`ExitStatus::Invalid` = 2, `ExitStatus::Failed` = 4); failed tasks (1) and held releases (3) travel in views via `Exits`.

## Adding a command

1. Define `<Group><Action>View` (with `pub v: u32` first, `Serialize`, `Exits`) and its entry function in `<module>/commands/<group>_<action>_view.rs`.
2. Re-export both from `<module>/mod.rs` and update snapshots with `UREPO_BLESS=1 cargo test -p urepo-policies --test api --locked`.
3. Add a JSON golden under `tests/suite/contracts/golden/views/` and wire the CLI subcommand in `urepo-cli`.
