# urepo-core

`urepo-core` holds each domain rule of urepo. Examples are the configuration, the graphs, the keys, the stores, the scheduler, tools, stacks, releases, the commands of continuous integration, and the checks. It depends only on `urepo-sys`, and it never names Tokio.

## Layers and modules

`lib.rs` declares 18 top-level modules. The table lists them by layer. A module uses only modules of lower layers.

- `lib.rs` also exports `Error`, `ExitStatus`, `Exits`, and `Fault`.
- The `mod.rs` of each folder holds only `mod` declarations and re-exports.
- A folder with more than ten files divides into private sub-folders.

| Module | Layer | Holds |
| --- | --- | --- |
| `model/` | 0 | Pure domain values: `names/`, `values/` (with `DryRun`), `workspace/`, `relative_path`, and `words` |
| `machine_state.rs` | 0 | The only place for the paths of the workspace state in `.urepo/local` |
| `ignore/` | 0 | The `.gitignore` engine on `globset` (`IgnoreRules`, `EntryKind`), public for `urepo-ext` |
| `actions/` | 0 | The GitHub Actions environment variables (`environment.rs`): the step outputs, the step summary, and which job writes the store |
| `config/` | 1 | The raw TOML files (`files/` with `lock_file.rs`, and `tables/`), the loader, the diagnostics, and the checks across files |
| `git/` | 1 | The only git runner (`Repository`, `Tracked`, `CommitTree`, `GitError`) |
| `extension/` | 2 | The `Extension` trait, the five questions and their answers (`message.rs`), `Registry`, and `ExtensionCatalog` |
| `key/` | 2 | Key documents, streamed canonical JSON and BLAKE3, `InputFiles`, the `InputCache` with the kept file hashes, and tool pins |
| `graph/` | 3 | The discovery of the workspace (`discovery/`: one walk, then the questions to the extensions), the assembly of the graph (`build.rs`, `graph.rs`), the topological order, and the `project list` and `project show` views |
| `tool/` | 3 | The bundled `Catalog` (in a `OnceLock`), the one-pass `Archive` unpacker, the lock writer, and the switch to the pinned `urepo`. Also `Toolbox`, and the `activate`, `install`, `tool list`, and `tool shell` views |
| `store/` | 3 | `records/`, `local/`, `remote/` (`Remote::objects(...) -> impl Objects + '_`), `layers.rs`, `WorkspaceStore`, and the `store status` and `store clean` views |
| `stack/` | 4 | `Stacks`, `StackDriver`, the port blocks of worktrees (`ports/`), and the `stack up`, `down`, `status`, and `logs` views |
| `run/` | 5 | `Scheduler` (`Scheduler::new`, `graph()`), the concurrent `walk.rs`, `survey.rs`, `keys/`, `execution/`, the `task run`, `why`, and `list` views, and the keys of continuous integration |
| `session/` | 6 | `Session`: opens a workspace one time, and makes `configuration`, `registry`, `graph`, `toolbox`, `store`, `scheduler`, and `stacks` lazily |
| `release/` | 7 | `capabilities/`: the `Forge`, `History`, `Trusted`, and `TaskRunner` seams. `reconciler/`: desired and live commits, the two gates, the commands of the release table, and the apply loop. `request.rs`: what a request asks for, in terms that name no forge. The `release status`, `plan`, `request`, `list`, and `ci apply` views |
| `check/` | 7 | `config check`: `configuration/` (graph, tools, lock, and the files that an extension generates) |
| `init/` | 7 | `config init` (`init::workspace`) and `config workflows` (`init::workflows`). Both write the files that an extension generates |
| `ci/` | 8 | `ci jobs`, `ci run`, the tasks of continuous integration for each runner label, and `TrustedRecords` |

`config` holds the files as they are written, and a key that is not there stays `None`. `graph` merges the defaults and the inferences of extensions into `model`.

## Conventions

- Import types without their path. Call entry functions through their module: `release::plan(...)`, `ci::jobs(...)`, `check::workspace(...)`, `init::workspace(...)`, `tool::install(...)`.
- `Session::open(sys, folder, catalog, outside)` owns the lazy stages of a workspace. The entry functions in layers 7 and 8 take `&Session`, and the capability traits defined above `session`.
- A function that touches the world takes `&dyn Sys` or `&Session`. Parsers are pure. Async work polls futures together and spawns nothing.
- Each command returns a `<Group><Action>View` struct with `Serialize`, `pub v: u32` first, public fields, and `Exits`. A command that changes something takes `DryRun` and has `pub dry_run: DryRun`, which serializes as a boolean.
- External integrations go through core traits (`Extension`, `StackDriver`, `Forge`, `History`, `ProjectChecks`). `urepo-ext` implements them, and `core::git::Repository` implements `History`.
- Entry functions return `urepo_old_core::Error`. The error types of modules implement `Fault`: `ExitStatus::Invalid` is 2, and `ExitStatus::Failed` is 4. Failed tasks (1) and held releases (3) go in views, through `Exits`.

## Add a command

1. Define `<Group><Action>View`, with `pub v: u32` first, `Serialize`, and `Exits`. Put it and its entry function in `<module>/commands/<group>_<action>_view.rs`.
2. Re-export both from `<module>/mod.rs`.
3. Add a JSON golden file in `tests/suite/contracts/golden/views/`.
4. Add the CLI subcommand in `urepo-cli`.
