# Limits and requirements

## Requirements

| Area | Requires |
| --- | --- |
| Building `urepo` | Rust 1.94 or newer (pinned in `rust-toolchain.toml`) |
| Running tasks | `sh`, plus `git` on `PATH` for tracked and ignored files |
| Stacks | Docker with Compose (`docker compose up --wait`) |
| Releases and `urepo config check` | A GitHub repository and token (`GITHUB_TOKEN` or `GH_TOKEN`) |
| Remote store | An S3-compatible bucket |

## Platforms

`urepo` targets Linux, macOS, and Windows across `x86_64` and `aarch64` (`windows-aarch64` is covered in the bundled tool catalog; release archives target Linux x86_64/aarch64, macOS x86_64/aarch64, and Windows x86_64).

The `./urepo` wrapper script is POSIX `sh`; Windows users install `urepo` directly or run inside Git Bash. On Windows, stopping a child process terminates the process itself rather than a POSIX process group.

## Design and operational limits

| Subject | Limit |
| --- | --- |
| Sandboxing | Tasks are not sandboxed; a task that reads a file its inputs do not declare can reuse a record it should not |
| Tool catalog | Ships `python`, `node`, `uv`, `pnpm`, `bun`, `pulumi`, and `railway`; Rust uses rustup via `rust-toolchain.toml` |
| Whole lock files | Changes to an enclosing `Cargo.lock`, `uv.lock`, or JS lockfile invalidate tasks under that workspace or project |
| Name segment | 64 ASCII characters |
| Task outputs | Archived in memory before writing to the store |
| Stack port leases | 199 blocks of 64 host ports (`20000` to `32735`); stale leases are removed manually |
| Remote store HTTP | Up to 3 attempts, 10-minute request timeout |
| GitHub API HTTP | 60-second request timeout, 100-page pagination cap with cycle detection |
| Rebase merges | Commits from rebase-merged PRs cannot be matched back to their PR, so the `approvals` gate holds |
| Forges and rollbacks | Releases target GitHub directly and do not automatically undo database migrations |
| Inferred tasks | `js` maps `:` to `-` in script names and keeps `build` tasks uncached when `package.json` declares no output directory, until a project file extends the task with `outputs`; `docker` does not read `.dockerignore` |

## What urepo has not verified against live systems

Most tests run inside the deterministic simulator (`urepo_sys::sim::World`), which cannot catch discrepancies against live external services:

| Area | Current verification state |
| --- | --- |
| GitHub API | Replay fixtures in `crates/ext/tests/fixtures/github/` and `github_sim` were written from GitHub REST API docs, not live recordings |
| Remote S3 store | Verified against `urepo_sys::sim::Bucket` (access-key prefix grants without live SigV4 checks); not tested against a real bucket |
| Docker and Compose | Verified with simulated processes and parsed sample output; not tested against a live Docker daemon |
| Tool catalog | Archive URLs and inner layouts have not been downloaded end to end on a clean machine |
| `./urepo` wrapper script | Verified against a local `file://` archive in a real shell; no published GitHub release has been fetched |

See [Testing and simulation](../internals/testing.md) for what the workspace test suite covers.
