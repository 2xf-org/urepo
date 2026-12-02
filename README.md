# urepo

One CLI for multi-language monorepos: cached tasks, locked tools, isolated stacks, and gated GitHub releases.

[Tutorial](docs/tutorial.md) · [Documentation](docs/README.md) · [Examples](#examples)

## How it works

urepo is a command-line tool that builds, tests and releases multi-language monorepos. It reads the `Cargo.toml`, `pyproject.toml` and `package.json` files a repository already has, works out how its Rust, Python and JavaScript projects depend on each other, and runs their tasks, such as `build` and `test`. It reruns only what changed and restores everything else from a cache on your machine or shared through S3.

Around that, urepo pins Python, Node, uv, pnpm and bun so everyone runs the same versions, and gives each git worktree its own Docker Compose stacks on its own ports. It plans CI so only projects with stale work run, and moves releases through environments like `dev` and `prod` as GitHub pull requests, gated by approvals and release windows. Its configuration is one file at the repository root, `.urepo/urepo.toml`, and projects need no files of their own.

## Getting started

Installing:

```bash
cargo install --locked urepo-cli
```

Using:

```bash
urepo config init        # detect Cargo, uv, JS, Docker across the repo and create .urepo/
urepo project list       # inspect every discovered workspace and standalone project
urepo run build          # run stale build tasks in parallel, restoring cached outputs
urepo task why lib:build # see the exact file or variable that made a task stale
urepo up api             # start a project's Compose stack on isolated worktree ports
urepo                    # open the three-pane terminal view (or `urepo ui` in a browser)
```

Prebuilt binaries for macOS, Linux, and Windows are attached to each [release](https://github.com/2xf-org/urepo/releases) (or install via `cargo binstall urepo-cli`), and `urepo config init` writes a `./urepo` wrapper script that downloads and verifies the exact version pinned in `.urepo/urepo.toml`. See [limits and requirements](docs/reference/limits.md) for platform support and external integrations not yet verified against live services.

### What `urepo` handles

| Area | Command | What it does |
| --- | --- | --- |
| [Workspaces](docs/concepts/workspace.md) | `urepo project list`, `show` | Discovers nested workspaces and standalone projects with no root manifest required |
| [Tasks and store](docs/concepts/tasks.md) | `urepo run`, `urepo task why` | Runs stale tasks, restores outputs from local disk or S3, and explains staleness |
| [Tools](docs/concepts/tools-and-stacks.md#tools) | `urepo tool install` | Locks exact Python, Node, uv, pnpm, and bun archives in `.urepo/urepo.lock` |
| [Stacks](docs/concepts/tools-and-stacks.md#stacks) | `urepo up`, `urepo stack down` | Starts Compose stacks and required services on isolated ports per git worktree |
| [Releases](docs/concepts/releases.md) | `urepo release plan`, `request` | Reconciles GitHub release PRs across environments, gates, rollout waves, and contracts |
| [CI workflows](docs/guides/ci.md) | `urepo ci jobs`, `run`, `result` | Plans a GitHub Actions matrix for stale projects only and posts one PR summary |
| [Extensions](docs/concepts/extensions.md) | `.urepo/extensions/` | Adds a language or deployer in one TOML file |
| [Views](docs/reference/cli.md#the-full-screen-view-and-urepo-ui) | `urepo`, `urepo ui`, `--json` | Renders the same command view as text, JSON, a terminal UI, or a local web page |

## Example

Take a multi-language monorepo with no root `Cargo.toml`, `package.json`, or `pyproject.toml`, and no per-project `urepo.toml` files:

```text
acme/
├── .urepo/
│   └── urepo.toml             # workspace root
├── apps/
│   ├── api/
│   │   ├── Cargo.toml         # depends on shared = { path = "../../packages/shared" }
│   │   └── src/main.rs
│   └── web/
│       ├── package.json       # depends on "@acme/ui": "file:../../packages/ui"
│       ├── bun.lock
│       └── src/app.js
└── packages/
    ├── shared/
    │   ├── Cargo.toml
    │   └── src/lib.rs
    ├── ui/
    │   ├── package.json       # "build" outputs dist/index.js
    │   └── src/button.js
    └── worker/
        ├── pyproject.toml     # uv project with pytest
        └── tests/test_worker.py
```

The workspace declares only its name, enabled extensions, path prefixes to trim, and locked tools:

```toml
# .urepo/urepo.toml
[workspace]
name       = "acme"
urepo      = "202612.2.0"
extensions = ["cargo", "js", "uv"]
roots      = ["apps", "packages"]

[tools]
bun = "1.3.10"
```

`urepo` discovers all five projects from their native manifests and wires `web:build` after `ui:build` and `web:install`:

```bash
$ urepo project list
project  path             origin
api      apps/api         cargo
shared   packages/shared  cargo
ui       packages/ui      js
web      apps/web         js
worker   packages/worker  uv

$ urepo task graph web
task         selected  after
ui:build     no
web:install  yes
web:build    yes       ui:build, web:install
```

Run `build` across every project, then run it again to hit the store:

```bash
$ urepo run build
task          state  time
api:build     ran    478ms
shared:build  ran    320ms
ui:build      ran    22ms
web:install   ran    13ms
web:build     ran    36ms

$ urepo run build
task          state
api:build     current
shared:build  current
ui:build      current
web:install   current
web:build     current
```

Edit `packages/ui/src/button.js`, ask why `ui:build` is stale, and rebuild only what changed:

```bash
$ urepo task why ui:build
task    ui:build
state   stale
reason  no record under its key
key     4fa3c99

changed  before   after
inputs   b35fa2a  66ae53b

input file                 change
packages/ui/src/button.js  modified

$ urepo run build
task          state    time
api:build     current
shared:build  current
ui:build      ran      20ms
web:install   current
web:build     ran      17ms
```

## Documentation

- [Tutorial](docs/tutorial.md): build `tally` from an empty folder.
- [Documentation index](docs/README.md): concepts, guides, references, and internals.
- [Commands](docs/reference/cli.md) and [configuration](docs/reference/config.md): every subcommand, flag, and key.
- [Architecture](docs/internals/architecture.md), [testing](docs/internals/testing.md), and [releases](docs/internals/releases.md): crate layout, policies, deterministic simulation, and publishing.

### Examples

| Example | Shows |
| --- | --- |
| [`tally`](examples/tally) | Three projects with `inputs`, `outputs`, `after`, `cache = false`, early cutoff, and a root task |
| [`release`](examples/release) | Three environments, rollout waves, a release window, `before`/`finally` tasks, and a contract |
