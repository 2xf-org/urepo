# urepo

A tool for managing large monorepos.

[Tutorial](docs/tutorial.md) · [Documentation](docs/README.md) · [Examples](#examples)

## How it works

urepo is a command-line tool that builds, tests and releases multi-language monorepos. It reads the `Cargo.toml`, `pyproject.toml` and `package.json` files a repository already has, works out how its Rust, Python and JavaScript projects depend on each other, and runs their tasks, such as `build` and `test`. It reruns only what changed and restores everything else from a cache on your machine or shared through S3.

Around that, urepo pins Python, Node, uv, pnpm and bun so everyone runs the same versions, and gives each git worktree its own Docker Compose stacks on its own ports. It plans CI so only projects with stale work run, and moves releases through environments like `dev` and `prod`, gated by approvals and release windows. Its configuration is one file at the repository root, `.urepo/urepo.toml`.

## Getting started

Installing, on Linux and macOS:

```bash
curl -fsSL https://github.com/2xf-org/urepo/releases/latest/download/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://github.com/2xf-org/urepo/releases/latest/download/install.ps1 | iex
```

You install urepo once. In a repository whose `.urepo/urepo.toml` pins another version, `urepo` downloads that version, checks it, and runs it in its own place.

Using:

```bash
urepo config init        # detect Cargo, uv, JS, Docker across the repo and create .urepo/
urepo project list       # inspect every discovered workspace and standalone project
urepo run build          # run stale build tasks in parallel, restoring cached outputs
urepo task why lib:build # see the exact file or variable that made a task stale
urepo up api             # start a project's Compose stack on isolated worktree ports
urepo                    # open the three-pane terminal view
```

The [tutorial](docs/tutorial.md) goes through each step, and [the requirements](docs/reference/limits.md#requirements) list what urepo needs to run.

## What urepo does

Every part below uses one repository, `acme`, with Rust, JavaScript and Python projects:

```text
acme/
├── .urepo/
│   └── urepo.toml             # the workspace: extensions, tools, environments
├── apps/
│   ├── api/
│   │   ├── Cargo.toml         # depends on shared = { path = "../../packages/shared" }
│   │   ├── compose.yaml       # the api's local services
│   │   ├── urepo.toml         # the api's stack and releases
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
    │   ├── package.json       # "build" writes dist/index.js
    │   └── src/button.js
    └── worker/
        ├── pyproject.toml     # uv project, tested with pytest
        └── tests/test_worker.py
```

```toml
# .urepo/urepo.toml
[workspace]
name       = "acme"
urepo      = "202612.3.8"
extensions = ["cargo", "js", "uv", "compose", "github"]
roots      = ["apps", "packages"]

[tools]
bun = "1.3.10"
uv  = "0.10.9"
```

### Projects

urepo finds each project from its manifest and links projects through the dependencies those manifests declare. [Workspaces and projects](docs/concepts/workspace.md)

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

### Tasks and the cache

Extensions give each project its usual tasks, such as `build`, `test` and `lint`. `urepo run build` runs every stale `build` in parallel and stores what it produced. The second run finds everything in the store. Set `[store] remote` to an S3 bucket to share it with CI and the team. [Tasks, keys and the store](docs/concepts/tasks.md)

```bash
$ urepo run build
task          state  time
api:build     ran    175ms
shared:build  ran    115ms
ui:build      ran    49ms
web:install   ran    32ms
web:build     ran    12ms

$ urepo run build
task          state
api:build     current
shared:build  current
ui:build      current
web:install   current
web:build     current
```

### Why a task is stale

Edit `packages/ui/src/button.js` and urepo names the change. The rebuild reruns `ui:build`, then `web:build`, which uses its output.

```bash
$ urepo task why ui:build
task    ui:build
state   stale
reason  no record under its key
key     ff72171

changed  before   after
inputs   b5c5fcf  fb148f4

input file                 change
packages/ui/src/button.js  modified

$ urepo run build
task          state    time
api:build     current
shared:build  current
ui:build      ran      13ms
web:install   current
web:build     ran      12ms
```

### CI

`urepo ci jobs` turns stale work into a GitHub Actions matrix with one job per project. After the `button.js` edit, only `ui` and `web` get jobs. `urepo config init` writes the workflow that calls it. [CI workflows](docs/guides/ci.md)

```bash
$ urepo ci jobs
job                runner         stale tasks
ui+ubuntu-latest   ubuntu-latest  ui:build
web+ubuntu-latest  ubuntu-latest  web:build
```

### Tools

`[tools]` pins exact versions of Python, Node, uv, pnpm and bun. `urepo tool lock` records every platform's archive checksum from the vendor's published checksums in `.urepo/urepo.lock`, every download is checked against it, and tasks install the tools they need and run with them first on `PATH`. Rust stays with rustup and `rust-toolchain.toml`. [Tools](docs/concepts/tools-and-stacks.md#tools)

### Stacks

A project lists its Docker Compose file and the ports it needs:

```toml
# apps/api/urepo.toml
[stack]
compose = "compose.yaml"
ports   = ["api"]
```

`urepo up api` starts the stack and streams its logs. Each git worktree gets its own Compose project and its own block of host ports, passed in as `UREPO_PORT_API_API`, so two worktrees can run the same stack side by side. [Stacks](docs/concepts/tools-and-stacks.md#stacks)

### Releases

Environments form a chain in the root file, and each project says how to deploy itself:

```toml
# .urepo/urepo.toml
[environment.dev]
source = "main"
auto   = true

[environment.prod]
after     = "dev"
approvals = 1
approvers = ["mara"]
```

```toml
# apps/api/urepo.toml
[release.dev]
apply = "sh deploy.sh {environment} {commit}"

[release.prod]
apply  = "sh deploy.sh {environment} {commit}"
window = { days = ["mon", "tue", "wed", "thu"], from = "09:00", to = "16:00", zone = "America/New_York" }
```

Each passing commit on `main` that touches `api` goes to `dev` on its own. `urepo release request api@prod` records a request for the commit live in `dev`. Once `mara` runs `urepo release approve api@prod`, urepo runs `apply` inside the window. GitHub deployments record what is live, so there is no release server to run. [Releases and contracts](docs/concepts/releases.md)

### Extensions and views

A language urepo doesn't know is one file in `.urepo/extensions/`, such as a `go.mod` detector with a `go test ./...` task. [Extensions](docs/concepts/extensions.md)

Every command prints text, or one JSON document with `--json`. `urepo` alone opens a terminal view of tasks and releases. [Commands](docs/reference/cli.md)

## Documentation

- [Tutorial](docs/tutorial.md): build `tally` from an empty folder.
- [Documentation index](docs/README.md): concepts, guides, references, and internals.
- [Commands](docs/reference/cli.md) and [configuration](docs/reference/config.md): every subcommand, flag, and key.
- [Architecture](docs/internals/architecture.md), [testing](docs/internals/testing.md), and [releases](docs/internals/releases.md): how urepo itself is built and tested.

### Examples

| Example | Shows |
| --- | --- |
| [`tally`](examples/tally) | Three projects with `inputs`, `outputs`, `after`, `cache = false`, early cutoff, and a root task |
| [`release`](examples/release) | Three environments, rollout waves, a release window, `before`/`finally` tasks, and a contract |
