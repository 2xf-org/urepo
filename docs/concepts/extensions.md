# Extensions

An extension tells urepo how to find projects, infer tasks, add task inputs, or release a project. One extension also holds the releases and generates the workflows. You do not turn an extension on. Each extension acts when the files that it reads exist.

## When an extension acts

- `cargo`, `uv`, and `js` look for their manifests in each folder of the workspace. To stop one, name it in `[workspace] skip`, such as `skip = ["uv"]`.
- Docker Compose runs the stacks that a `[stack]` table declares.
- `github` holds the releases when the root file has an `[environment.<name>]` table, or a project has a release table.
- `pulumi` releases a project whose release table has `use = "pulumi"`.
- A local extension in `.urepo/extensions/<name>.toml` acts because its file exists.

Two extensions that infer the same task name for one project are an error. To correct it, use one of these methods:

- Define `[task.<name>]` in the project file. It replaces both tasks.
- Set `<name> = false` under `[task]` in the project file. It removes the task.
- Skip one of the extensions.

## Built-in extensions

urepo has four built-in extensions that read projects or release them. It also has the [`github`](#github) extension, and it uses Docker Compose:

| Extension | Detects | Edges | Inferred tasks | Extra inputs |
| --- | --- | --- | --- | --- |
| `cargo` | Cargo workspaces and standalone `Cargo.toml` packages, in any folder (`cargo metadata --format-version 1 --no-deps`) | Normal and build `path` dependencies between workspaces and standalone crates, and from the root of each Cargo workspace to its members | `build`, `test`, `lint`, and `format`, at the root of each Cargo workspace or standalone crate | The enclosing `Cargo.lock`, `Cargo.toml`, `rust-toolchain.toml`, and `.cargo/config.toml` |
| `uv` | `[tool.uv.workspace]` roots and standalone `[project]` packages, in any folder | `[tool.uv.sources]` with `workspace = true` or a relative `path` | `test` (pytest), `lint` and `format` (Ruff), and `types` (mypy, Pyright, or ty), each under `uv run --locked` | The enclosing `uv.lock` and `pyproject.toml` |
| `js` | `pnpm-workspace.yaml`, `package.json` `workspaces`, and standalone `package.json` packages, in any folder | Package names in the same workspace, and relative path specifiers (`file:`, `link:`, `portal:`, relative `workspace:`) | A local `install` task, and one task for each script | The enclosing lockfiles (`package-lock.json`, `pnpm-lock.yaml`, `yarn.lock`, `bun.lock`, `bun.lockb`), `pnpm-workspace.yaml`, and the `package.json` files above the project |
| `pulumi` | Nothing. A release table names it with `use = "pulumi"` | None | None. It supplies `plan` and `apply` for a Pulumi project | None |

No language extension needs a manifest at the root of the repository. `cargo`, `uv`, and `js` find nested workspaces and standalone projects in the whole tree. They skip hidden folders, such as `.railway` or `.github`. They connect projects through relative path dependencies, also when there is no root workspace file.

### cargo

`cargo` gives each Cargo workspace, or each standalone crate, four tasks:

| Task | Command |
| --- | --- |
| `build` | `cargo build --workspace --locked` |
| `test` | `cargo test --workspace --locked` |
| `lint` | `cargo clippy --workspace --all-targets --locked -- -D warnings` |
| `format` | `cargo fmt --all --check` |

Each task runs one time for the whole Cargo workspace, in the folder of the Cargo workspace. Thus the crates share one build of their dependencies, and Cargo spreads the work over the processors. `--locked` makes sure that a task never changes `Cargo.lock`.

When the root `Cargo.toml` declares `[workspace] default-members`, `build`, `test`, and `lint` run without `--workspace`. Cargo then uses only the default members. `format` always checks all crates.

- The tasks belong to the project at the folder of the Cargo workspace. This project depends on each member, so a change to any member makes the tasks stale.
- A member has no inferred task. A command that asks a member for `test` fails, and the error names the task of the root, such as `cloud:test`. To test one crate, run `urepo x cargo test -p <crate>`.
- `[dev-dependencies]` do not make edges. Thus a cycle between crates that only the tests cause is not an error.

The `cargo` tasks get the Cargo variables of the caller:

- `RUSTFLAGS` and `RUSTDOCFLAGS` change what the compiler makes, so they are in the key, as with `pass`.
- `CARGO_BUILD_JOBS`, `CARGO_INCREMENTAL`, `CARGO_PROFILE_DEV_DEBUG`, `CARGO_PROFILE_TEST_DEBUG`, `CARGO_TARGET_DIR`, and `RUSTC_WRAPPER` change only how it builds. They are not in the key, as with `ambient`.

Thus a compile cache such as sccache works when you set `RUSTC_WRAPPER` before urepo runs. See [A compile cache for Rust](../guides/ci.md#a-compile-cache-for-rust).

To read the crates, `cargo` runs `cargo metadata`. Its `PATH` starts with the folders that a task `PATH` has after the tools: the `bin` folder of rustup, then the system folders. Your `PATH` comes after them. Thus `cargo metadata` uses the same `cargo` as the tasks, and not a shim that is earlier on your `PATH`.

### uv

`uv` infers a task only when the project configures its tool:

| Task | Command | When |
| --- | --- | --- |
| `test` | `uv run --locked pytest` | `pyproject.toml` has `[tool.pytest.ini_options]`, or the project has a `tests` folder |
| `lint` | `uv run --locked ruff check .` | `pyproject.toml` has `[tool.ruff]` |
| `format` | `uv run --locked ruff format --check .` | `pyproject.toml` has `[tool.ruff]` |
| `types` | `uv run --locked mypy .`, `uv run --locked pyright`, or `uv run --locked ty check` | `pyproject.toml` has `[tool.mypy]`, `[tool.pyright]`, or `[tool.ty]`, in this order of preference |

### js

`js` finds the package manager of each workspace or standalone project: `npm`, `pnpm`, `yarn`, or `bun`. It reads the `packageManager` field first. Then it looks for the nearest enclosing lockfile or `pnpm-workspace.yaml`. Without these, it uses `npm`.

Each workspace root or standalone project with dependencies or a lockfile has one `install` task:

- The task is local (`local = true`). Its records stay on the machine, and its key does not go into portable keys.
- The task is stale when `node_modules` is missing on disk.
- CI does not run it as a job of its own. It runs before the tasks that wait for it.

Each script of `package.json` is a task. A `:` in the script name becomes `-`, so `build:prod` is the task `build-prod`. Each script waits for `^install` and `^build`. Thus a shared package that you link with `file:` installs its dependencies and builds before the apps that use it.

Three script names are cached and run in CI:

| Script | Cached | Runs in CI | `outputs` |
| --- | --- | --- | --- |
| `build` | yes | yes | From `package.json`: `main`, `module`, `types`, `typings`, `exports`, `files`, and `bin`. A `files` entry that names one file in a folder, such as `server/proxy.mjs`, is a source file, and is not an output |
| `test`, `lint` | yes | yes | none |
| every other script | no | no (local) | none |

A project file changes this for one task. For example, `[task.build-storybook]` with `cache = true`, `outputs = ["storybook-static"]`, and `local = false` caches the Storybook build and runs it in CI.

### github

`github` is the extension that connects urepo to GitHub. The rules of urepo do not name GitHub: they name requests, deployments, environments, and releases. Each thing that only GitHub has is in this extension:

- It keeps each request as a run of the release workflow, and each attempt as a GitHub deployment. See [Releases on GitHub](releases.md#releases-on-github).
- It generates `.github/workflows/check.yml` and `.github/workflows/release.yml` from the configuration. See [Generated workflows](../guides/ci.md#generated-workflows).
- It reads the steps and the variables of your repository from `.urepo/github/steps.yml` and `.urepo/github/env.yml`.
- It reads the `[github]` table, and the `github` key of each `[environment.<name>]` table.

A different forge, such as GitLab, needs a different extension. That extension keeps the requests and the deployments in its own service, and generates its own pipeline files. The gates, the environments, and the commands stay the same.

## Local extensions

A local extension adds a different language with one file, `.urepo/extensions/<name>.toml`. The file detects folders that hold a marker file. It gives tasks to each folder that it detects:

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

A local extension answers only from its file. A built-in extension is Rust code that answers five questions: `discover`, `tasks`, `inputs`, `plan`, and `apply`. [Extension file](../reference/config.md#extension-file) gives the keys of the file.
