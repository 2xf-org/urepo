# urepo-ext

`urepo-ext` holds the built-in extensions of `urepo`, the runner of local extensions (`Local`), and the drivers for Compose and GitHub. It depends only on `urepo-core` and `urepo-sys`, and it never names Tokio. [Extensions](../../docs/concepts/extensions.md) tells what each extension does for a user.

## Public surface

`urepo-ext` exports 10 names:

- `built_in_names()` and `available(&Configuration)` connect the built-in and local extensions to `Configuration::load` and `Registry::new`. To add a built-in extension, add one entry to `BUILT_IN` and one to `available`, in `src/catalog.rs`.
- `Cargo`, `Uv`, `Js`, `Pulumi`, and `Local` each have `::new(...)` and implement `Extension`.
- `Compose` and `Github` do not implement `Extension`. `Compose` implements `StackDriver`, and `Github` implements `Forge`.
- `WorkflowError` tells why `Github` cannot generate the workflows.

## Built-in extensions

| Extension | Detects | Edges | Tasks | Extra inputs |
| --- | --- | --- | --- | --- |
| `cargo` | Cargo workspaces and standalone `Cargo.toml` packages, in any folder (`cargo metadata --format-version 1 --no-deps`) | Normal and build `path` dependencies between workspaces and standalone crates, and from the root of each Cargo workspace to its members | `build`, `test`, `lint`, and `format`, one time for each Cargo workspace (`--workspace`) | The enclosing `Cargo.lock`, `Cargo.toml`, `rust-toolchain.toml`, and `.cargo/config.toml` |
| `uv` | `[tool.uv.workspace]` roots and standalone `[project]` packages, in any folder | Dependencies with `workspace = true` or a relative `path` in `[tool.uv.sources]` | `test` (pytest, or a `tests` folder), `lint` and `format` (Ruff), and `types` (mypy, Pyright, or ty) | The enclosing `uv.lock` and `pyproject.toml` |
| `js` | `pnpm-workspace.yaml`, `package.json` `workspaces`, and standalone `package.json` packages, in any folder | Package names in the same workspace, and relative path specifiers (`file:`, `link:`, `portal:`, relative `workspace:`) | A local `install`, and one task for each `package.json` script. `-` replaces `:`, so `build:prod` runs as `build-prod`. Each script waits for `^install` and `^build`, and `build` gets inferred outputs | The enclosing lockfiles (`package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb`), `pnpm-workspace.yaml`, and the `package.json` files above the project. `install` needs `node_modules` on disk |

Notes about each extension:

- `cargo`:
  - It finds Cargo workspaces and standalone crates in the whole tree.
  - It keeps the output of `cargo metadata` for each Cargo root in `.urepo/local/cargo-metadata.json`, while its `Cargo.toml` files and `Cargo.lock` have the same hashes.
  - It gives the root of each Cargo workspace the four tasks and an edge to each member.
  - It omits `[dev-dependencies]` from the edges, to keep the graph acyclic.
  - Its tasks get the Cargo variables of the caller. `RUSTFLAGS` and `RUSTDOCFLAGS` go into the key. The variables that change only how Cargo builds, such as `RUSTC_WRAPPER`, stay out of the key.
  - `target/` is not an output in the store.
- `uv`:
  - It finds nested `[tool.uv.workspace]` roots and standalone `[project]` folders in the whole tree.
  - It skips a virtual workspace container (`[tool.uv] package = false`) that has no dependencies and no tasks.
  - It uses the `[tool.uv.sources]` of the root, and connects relative `path` sources between standalone projects.
- `js`:
  - It finds the package manager of each workspace or standalone project: `npm`, `pnpm`, `yarn`, or `bun`. It reads `packageManager` first, then the nearest enclosing lockfile or `pnpm-workspace.yaml`, and uses `npm` without these.
  - It changes `:` to `-` in script names. A collision or a name that is not valid is an error.
  - It gives one local `install` task that checks for `node_modules`, and puts each script after `^install` and `^build`.
  - [`docs/concepts/extensions.md`](../../docs/concepts/extensions.md#js) gives the rule for the script tasks.
- `compose` implements `urepo_old_core::stack::StackDriver`. It makes the network overrides of each worktree, and runs `docker compose up --wait`, `down`, `ps`, and `logs --follow`. It parses the output of `ps`.
- `cargo`, `uv`, `js`, and `Local` look for their manifests in the folders of the one walk of the core. The walk skips hidden folders, `node_modules`, and the folders that git ignores.

## github

`src/github/` holds each thing that only GitHub has. The core names requests, deployments, environments, and releases, and never the runs or the inputs of a workflow.

`Github::new(root)` implements `urepo_old_core::release::Forge` on the REST API of GitHub, through `Sys::http`. The git history is in `urepo_old_core::git::Repository`, not here. `Github` does these operations:

- It writes the deployments that record releases, with the task `urepo:<project>` and the status `success` with `auto_inactive: false`.
- It reads the live commit, newest first.
- It reads as requests the `workflow_dispatch` runs of the release workflow on the main branch, newest first.
- It reads branch heads, and dispatches the workflow.
- `runs.rs` writes a request into the inputs of a dispatch, and reads it back from the name of the run.

`Github` also generates the workflows, in `workflows.rs`:

- `Github::workflows(sys, graph)` returns `check.yml` and `release.yml` for a workspace. It fills the templates `check.yml` and `release.yml` of this folder from the configuration.
- It copies `.urepo/github/steps.yml` and `.urepo/github/env.yml` into the workflows, after `saphyr` reads each file as YAML.
- `Github::first_workflows(credentials)` returns `check.yml` for `urepo config init`.
- `Github::WORKFLOWS_COMMAND` is the command that `urepo config check` names when a workflow differs.

It reads these environment variables:

- `GITHUB_TOKEN`, or else `GH_TOKEN`.
- `GITHUB_REPOSITORY`. Without it, `Github` uses `git remote get-url origin`, and keeps the result in a `OnceLock`.
- `GITHUB_API_URL`. The default is `https://api.github.com`.

The release workflow is `.github/workflows/release.yml`. Pagination stays on the same origin of the `Link` header, detects cycles of visited URLs, and stops at 100 pages. Each request has a timeout of 60 seconds. The internal `ApiError` converts directly to `ReleaseError`, and keeps the handling of 403 rate limits.

## Local

`Local::new(file, root)` runs a repository extension in `.urepo/extensions/<name>.toml`. It detects the folders of the workspace walk that hold its `[detect] file`. It gives the `[task.N]` tables to each project that it detects.

## Tests

```bash
cargo test -p urepo-ext
```

- `tests/fixtures/cargo-metadata.json`: a recorded output of `cargo metadata`.
- `tests/fixtures/github/`: hand-written REST API replay fixtures, which `tests/suite/github/replay.rs` tests.
- `tests/suite/support/github_sim/`: a simulated GitHub HTTP service that implements `urepo_sys::sim::Service`, for end-to-end tests of releases, CI, and permissions.
