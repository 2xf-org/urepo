# Limits and requirements

This page lists what urepo needs, the platforms that it runs on, its known limits, and the areas that have no test against live services.

## Requirements

| Area | Requires |
| --- | --- |
| Building `urepo` | Rust 1.94 or newer, pinned in `rust-toolchain.toml` |
| Running tasks | `sh`, and `git` on `PATH` for the files that git tracks and ignores |
| Stacks | Docker with Compose (`docker compose up --wait`) |
| Releases | A GitHub repository and a token (`GITHUB_TOKEN` or `GH_TOKEN`) |
| Remote store | An S3-compatible bucket |
| `install.sh` | `curl`, `tar`, and `sha256sum` or `shasum` |
| `install.ps1` | Windows PowerShell 5.1 or PowerShell 7 |

## Platforms

`urepo` runs on Linux, macOS, and Windows, on `x86_64` and `aarch64`.

- The release archives are for Linux `x86_64` and `aarch64`, macOS `x86_64` and `aarch64`, and Windows `x86_64`. Windows on Arm runs the Windows `x86_64` archive.
- The built-in tool catalog also has archives for `windows-aarch64`.
- On Windows, urepo stops a child process itself, and not a POSIX process group.

## Design and operational limits

| Subject | Limit |
| --- | --- |
| Sandbox | urepo does not isolate tasks. A task that reads a file that its inputs do not declare can use a record that is not correct |
| Tool catalog | The catalog has `python`, `node`, `uv`, `pnpm`, `bun`, `pulumi`, and `railway`. Rust uses rustup and `rust-toolchain.toml` |
| Lock files of languages | A change to an enclosing `Cargo.lock`, `uv.lock`, or JS lockfile makes stale all tasks of that workspace or project |
| Name segment | 64 ASCII characters |
| Task outputs | urepo makes the archive of the outputs in memory before it writes the archive to the store |
| Kept file hashes | Some tools, such as `cp -p` or `rsync -a`, write new contents but keep the size and the modification time of a file. Then urepo can use an old hash. Delete `.urepo/local/hashes.json` to make urepo read each file again |
| Stack ports | 199 blocks of 64 host ports (`20000` to `32735`). A hash of the worktree folder selects the block, so two worktrees can get the same block. `urepo up` then names the port that is in use |
| Remote store HTTP | A maximum of 3 attempts, and a timeout of 10 minutes for each request |
| GitHub API HTTP | A timeout of 60 seconds for each request, and a maximum of 100 pages, with detection of page cycles |
| Forges and rollbacks | Only the `github` extension holds releases. A different forge needs a different extension. urepo does not undo database migrations |
| Inferred tasks | `js` changes `:` to `-` in script names. A `build` whose `package.json` declares no output folder has no outputs, until a project file gives it `outputs` |

## What has no test against live services

Most tests run in the deterministic simulator, `urepo_sys::sim::World`. The simulator cannot find differences from live external services:

| Area | Current state |
| --- | --- |
| GitHub API | The replay fixtures in `crates/ext/tests/fixtures/github/` and `github_sim` come from the GitHub REST API documentation, not from live recordings |
| Remote S3 store | Tests use `urepo_sys::sim::Bucket`, with access-key prefix grants and without live SigV4 checks. No test uses a real bucket |
| Docker and Compose | Tests use simulated processes and parsed sample output. No test uses a live Docker daemon |
| Tool catalog | No test downloads the archives and checks their layouts on a clean machine |

[Testing and simulation](../internals/testing.md) tells what the test suite covers.
