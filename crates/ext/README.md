# urepo-ext

`urepo-ext` holds the built-in extensions compiled into `urepo`, the `Local` extension runner, and the Compose and GitHub capability drivers. It depends only on `urepo-core` and `urepo-sys`, never names Tokio, and enforces its 3-layer internal DAG with [`modules.toml`](modules.toml).

## Public surface

`urepo-ext` exports 10 names (guarded by `crates/policies/api/urepo-ext.txt` and `urepo-ext-usage.txt`):

- `built_in_names()` and `available(&Configuration)`: wire built-in and local extensions into `Configuration::load` and `Registry::new`. Adding a built-in extension is one entry in `BUILT_IN` (`src/catalog.rs`).
- `Cargo`, `Uv`, `Js`, `Docker`, `Compose`, `Github`, `Local`: each exposes `::new(...)` and implements its core traits (`Extension`, `StackDriver`, `GitHub`, `PullRequestComment`, `Conditions`, `ProjectChecks`).

## Built-in extensions

| Extension | Detects | Edges | Tasks | Extra inputs |
| --- | --- | --- | --- | --- |
| `cargo` | Cargo workspaces and standalone `Cargo.toml` packages anywhere in the repository (`cargo metadata --format-version 1 --no-deps`) | `path` normal and build dependencies across workspaces or standalone crates | `build`, `test`, `lint`, `format` (`-p <crate>`) | Enclosing `Cargo.lock`, `Cargo.toml`, `rust-toolchain.toml`, `.cargo/config.toml`; plus dev-dependency member files for `test` and `lint` |
| `uv` | `[tool.uv.workspace]` roots and standalone `[project]` packages anywhere in the repository | Dependencies with `workspace = true` or relative `path` in `[tool.uv.sources]` | `test` (pytest/`tests`), `lint` (ruff), `types` (mypy/pyright/ty) | Enclosing `uv.lock`, `pyproject.toml` |
| `js` | `pnpm-workspace.yaml`, `package.json` `workspaces`, and standalone `package.json` packages anywhere in the repository | Sibling workspace package names and relative path specifiers (`file:`, `link:`, `portal:`, relative `workspace:`) | Local `install` plus one task per `package.json` script (`:` replaced by `-`, so `build:prod` runs as `build-prod`), with `^build` ordering and inferred build outputs | Enclosing lockfiles (`package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb`), `pnpm-workspace.yaml`, ancestor `package.json`; `node_modules` presence on `install` |
| `docker` | None (projects declare `[image.N]` in `urepo.toml`) | None | `image-<name>` per `[image.<name>]` | `context` patterns + Dockerfile |

Notes on specific extensions:

- `cargo` discovers Cargo workspaces and standalone crates anywhere in the tree, caches `cargo metadata` per Cargo root while tracked manifests hash identically, omits `[dev-dependencies]` from project edges to keep the graph acyclic, and adds dev-dependency files to `test` and `lint` via `inputs`. `target/` stays out of store outputs.
- `uv` discovers nested `[tool.uv.workspace]` roots and standalone `[project]` folders across the tree (skipping virtual `[tool.uv] package = false` workspace containers with no dependencies or tasks), inherits root `[tool.uv.sources]`, and connects relative `path` sources across standalone projects.
- `js` auto-detects `npm`, `pnpm`, `yarn`, or `bun` per workspace or standalone project (`packageManager` first, then nearest enclosing lockfile or `pnpm-workspace.yaml`, fallback `npm`), maps `:` to `-` in script names (collisions or invalid names return an error), emits one local-only `install` task with `node_modules` presence checks, orders build and verification scripts after `^build`, infers `build` outputs from `package.json` (defaulting to `cache = false` when none can be inferred), keeps non-check scripts (`dev`, `preview`, `format`, `deploy`, helpers) local and uncached outside `urepo ci jobs`, and adds `confirm` on `deploy`/`publish`/`release`.
- `docker` runs `docker build --iidfile`, tags with the first 12 hex digits of the image id, pushes to `[store] images` when configured (recording the registry digest via `docker image inspect`), and writes `.urepo/local/image-<name>.digest`. Its `ProjectChecks` impl checks Dockerfiles for floating base tags (`src/floating_tag.rs`) and verifies `.urepo/local` is git-ignored.
- `compose` implements `urepo_core::stack::StackDriver`, generating worktree-scoped network overrides, `docker compose up --wait`, `down`, `ps` parsing, and `logs --follow`.
- `cargo`, `uv`, `js`, and `Local` all share `urepo_core::ignore::IgnoreRules` via `src/asking.rs`, skipping hidden dot-folders, `node_modules`, and git-ignored folders during discovery.

## `github`

`Github::new(root)` implements three core traits over GitHub's REST API through `Sys::http` (git history lives in `urepo_core::git::Repository`, not here):

- `urepo_core::release::GitHub`: the deployments that record releases (task `urepo:<project>`, status `success` with `auto_inactive: false`), the live commit read newest first, the release workflow's `workflow_dispatch` runs on the main branch read newest first as requests, branch heads, and workflow dispatch.
- `urepo_core::ci::PullRequestComment`: creates or updates one marker-tagged comment (`<!-- urepo:<marker> -->`) per pull request.
- `urepo_core::check::Conditions`: reads repository metadata, accounts/teams, deployment environments, `CODEOWNERS`, branch protection, and rulesets (fetching ruleset details concurrently).

Environment variables: `GITHUB_TOKEN` (else `GH_TOKEN`), `GITHUB_REPOSITORY` (falls back to `git remote get-url origin`, cached via `OnceLock`), and `GITHUB_API_URL` (default `https://api.github.com`). The release workflow is `.github/workflows/release.yml`. Pagination enforces same-origin `Link` boundaries, visited-URL cycle detection, a 100-page cap, and a 60-second request timeout. Internal `ApiError` converts directly to `ReleaseError` and `Unanswered`, preserving 403 rate-limit handling.

## `Local`

`Local::new(file, root)` runs repository extensions in `.urepo/extensions/<name>.toml`. It detects `[detect] file` folders in one ignore-aware walk, merges `[task.N]` tables, and executes `[commands]` entries via `sh -c` in the workspace root, serializing `urepo_core::extension::Request` to stdin and deserializing strict `v: 1` JSON answers from stdout.

## Tests

```bash
cargo test -p urepo-ext
```

- `tests/fixtures/cargo-metadata.json`: recorded Cargo metadata fixture.
- `tests/fixtures/github/`: hand-written REST API replay fixtures tested by `tests/suite/github/replay.rs` and `conditions_recorded.rs`.
- `tests/suite/support/github_sim/`: simulated GitHub HTTP service implementing `urepo_sys::sim::Service` for end-to-end release, CI, and permission tests.
