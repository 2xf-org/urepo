# Extensions

Extensions teach urepo how to discover projects, infer tasks, add extra task inputs, or drive deployments. Enable extensions in `.urepo/urepo.toml` under `[workspace] extensions`; order matters when two extensions supply a task with the same name (the first wins, and an explicit `[task.<name>]` overrides both).

## Built-in extensions

Seven extensions ship compiled into `urepo`:

| Extension | Detects | Edges | Inferred tasks | Extra inputs |
| --- | --- | --- | --- | --- |
| `cargo` | Cargo workspaces and standalone `Cargo.toml` packages anywhere in the repository (`cargo metadata --format-version 1 --no-deps`) | Normal and build `path` dependencies across workspaces or standalone crates | `build`, `test`, `lint`, `format` (`-p <crate>`, with `--locked` so a task never rewrites `Cargo.lock`) | Enclosing `Cargo.lock`, `Cargo.toml`, `rust-toolchain.toml`, `.cargo/config.toml`; dev-dependency member files for `test` and `lint` |
| `uv` | `[tool.uv.workspace]` roots and standalone `[project]` packages anywhere in the repository | `[tool.uv.sources]` with `workspace = true` or relative `path` | `test` (pytest), `lint` and `format` (ruff), `types` (mypy, pyright, or ty), each under `uv run --locked` | Enclosing `uv.lock`, `pyproject.toml` |
| `js` | `pnpm-workspace.yaml`, `package.json` `workspaces`, and standalone `package.json` packages anywhere in the repository | Sibling workspace package names and relative path specifiers (`file:`, `link:`, `portal:`, relative `workspace:`) | Local `install` (when dependencies or a lockfile exist) plus one task per script (`:` mapped to `-`), with `^build` ordering and inferred build outputs | Enclosing lockfiles (`package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb`), `pnpm-workspace.yaml`, ancestor `package.json`; `node_modules` presence on `install` |
| `docker` | None (uses `[image.<name>]` in `urepo.toml`) | None | `image-<name>` per declared image | `context` patterns and Dockerfile |
| `compose` | None (uses `[stack]` in `urepo.toml`) | None | None (supplies Docker Compose stack driver) | None |
| `github` | None | None | None (supplies GitHub API for releases and PR comments) | None |
| `pulumi` | None (named by `use = "pulumi"` in a release table) | None | None (supplies `current`, `plan`, and `apply` for a Pulumi project) | None |

`cargo` runs `cargo metadata` with the folders a task's `PATH` has after its tools (rustup's `bin` folder, then the system's) ahead of your `PATH`, so it finds the `cargo` that tasks run before a shim earlier on your `PATH`.

None of the language extensions require a manifest at the repository root. `cargo`, `uv`, and `js` each discover nested sub-workspaces and standalone projects across the tree (skipping hidden dot-folders such as `.railway` or `.github`), connecting projects through relative path dependencies even when no root workspace file exists.

`cargo` keeps `[dev-dependencies]` out of project graph edges so test-only cycles between crates remain valid, while adding dev-dependency source files to `test` and `lint` inputs so edits still invalidate tests.

`js` auto-detects `npm`, `pnpm`, `yarn`, or `bun` per workspace or standalone project by checking `packageManager` fields first, then the nearest enclosing lockfile or `pnpm-workspace.yaml`, falling back to `npm`. Each workspace root or standalone project with dependencies or a lockfile owns one local-only `install` task (`local = true`) that checks `node_modules` on disk, runs before script tasks, and stays out of standalone CI job targets and portable remote keys. Every script waits on `^build`, so shared packages build before apps. Three script names run in CI:

| Script | Cached | Runs in CI | `outputs` |
| --- | --- | --- | --- |
| `build` | yes | yes | Inferred from `package.json` (`main`, `module`, `types`, `typings`, `exports`, `files`, `bin`), except a `files` entry naming one file inside a folder, such as `server/proxy.mjs`, which ships a source file |
| `test`, `lint` | yes | yes | none |
| every other script | no | no (local) | none |

A project file changes any of this for one task, such as `[task.build-storybook] cache = true` with `outputs = ["storybook-static"]` and `local = false`.

## Local extensions

Add support for another language or deployment tool by creating `.urepo/extensions/<name>.toml` and listing `<name>` in `[workspace] extensions`.

A declarative local extension detects folders holding a marker file and attaches shared tasks to every detected project:

```toml
# .urepo/extensions/go.toml
[extension]
name   = "go"
schema = 1

[detect]
file = "go.mod"

[task.test]
description = "Run Go tests"
run         = "go test ./..."
```

For custom discovery, dynamic inputs, or release deployers (`use = "<name>"` in `[release.<env>]`), add a `[commands]` table naming shell commands for any of the seven extension questions (`discover`, `tasks`, `inputs`, `instances`, `current`, `plan`, `apply`):

```toml
# .urepo/extensions/platform.toml
[extension]
name   = "platform"
schema = 1

[commands]
current = "tools/release/current.sh"
plan    = "tools/release/plan.sh"
apply   = "tools/release/apply.sh"
```

Each command runs via `sh -c` in the workspace root, the release's checkout for `plan` and `apply`, reads one JSON request on standard input, and writes one JSON answer on standard output. Cached queries (`discover`, `tasks`, `inputs`) receive a restricted environment so credentials never leak into cached answers; release queries (`instances`, `current`, `plan`, `apply`) receive the caller's environment, and `current`, `plan`, and `apply` also get the project's locked tools first on `PATH`. See [Messages](../reference/messages.md) for every JSON schema.
