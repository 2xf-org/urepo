# urepo

urepo is one command-line program that builds, tests, and releases the projects of a repository. It finds each project from the files that the project already has, and extensions teach it new kinds of projects. It runs a task again only when its inputs change. It also installs the tools that the repository pins and starts the local services of each git worktree.

[Tutorial](docs/tutorial.md) · [Documentation](docs/README.md) · [Examples](#examples)

## Install

On Linux and macOS:

```bash
curl -fsSL https://github.com/2xf-org/urepo/releases/latest/download/install.sh | sh
```

On Windows, in PowerShell:

```powershell
irm https://github.com/2xf-org/urepo/releases/latest/download/install.ps1 | iex
```

The installer puts `urepo` in `~/.urepo/bin` and adds that folder to your `PATH`. Open a new shell after it runs.

Install urepo one time on each machine. Each repository pins its version of urepo in `.urepo/urepo.toml`. When the pin is a different version, `urepo` downloads that version, checks it, and runs it. [The requirements](docs/reference/limits.md#requirements) list what urepo needs.

## Start in two minutes

Do these steps in a repository that uses urepo.

1. Install every tool that the repository pins:

   ```bash
   urepo install
   ```

2. Add this line to `~/.zshrc`, then open a new shell. The hook puts the tools of the current project first on `PATH` when you change folders.

   ```bash
   eval "$(urepo activate zsh)"
   ```

   For bash, use `eval "$(urepo activate bash)"` in `~/.bashrc`. For fish, use `urepo activate fish | source` in `~/.config/fish/config.fish`.

3. Run the `build` task of every project. urepo runs only the stale tasks, in parallel.

   ```bash
   urepo run build
   ```

4. Run a program of the language with the pinned tools:

   ```bash
   urepo x cargo test -p core
   ```

To use urepo in a new repository, run `urepo config init` at its root. The command makes `.urepo/urepo.toml` and two GitHub Actions workflows. The [tutorial](docs/tutorial.md) makes a full workspace from an empty folder.

## What urepo does

Each section gives one feature and a link to its page.

### Projects

urepo finds the projects of a repository from their manifests, such as `Cargo.toml`, `pyproject.toml`, and `package.json`. It connects the projects through the dependencies that these manifests declare. A `urepo.toml` file makes a project of any other folder. [Workspaces and projects](docs/concepts/workspace.md)

```bash
$ urepo project list
project  path             origin
api      apps/api         cargo
shared   packages/shared  cargo
ui       packages/ui      js
web      apps/web         js
worker   packages/worker  uv
```

### Tasks and the store

Extensions give each project its usual tasks, such as `build`, `test`, and `lint`. urepo calculates a key from the inputs of each task. When the store has a record for that key, urepo restores the outputs and does not run the task. [Tasks, keys, and the store](docs/concepts/tasks.md)

```bash
$ urepo run build
task          state  time
shared:build  ran    115ms
api:build     ran    175ms

$ urepo run build
task          state
shared:build  current
api:build     current
```

`urepo task why <task>` names the file or the variable that made a task stale. A remote store in an S3 bucket shares the records with CI and with your team.

### Tools

The `[tools]` table pins exact versions of Python, Node, uv, pnpm, bun, Pulumi, and the Railway CLI. `urepo tool lock` writes the checksum of each archive to `.urepo/urepo.lock`. Each machine checks its downloads against these checksums. Rust stays with rustup and `rust-toolchain.toml`. [Tools](docs/concepts/tools-and-stacks.md#tools)

### Stacks

A project can declare a Docker Compose stack. `urepo up api` starts the stack of `api` and follows its logs. Each git worktree gets its own Compose project and its own block of host ports. Thus two worktrees can run the same stack at the same time. [Stacks](docs/concepts/tools-and-stacks.md#stacks)

### Continuous integration

urepo generates a GitHub Actions workflow that runs only the stale tasks. The workflow makes one job for each product of the workspace. A push to `main` writes its results to the remote store, and pull requests read them. `urepo config workflows` writes the workflows again after the configuration changes. [Continuous integration](docs/guides/ci.md)

### Releases

Environments, such as `dev`, `qa`, and `prod`, form a chain. urepo releases a project to an environment when two gates pass: the checks of the commit, and the release in the preceding environment. A request names one project, or `all` for each project that is behind. `urepo release status` shows the live commit of each project, and how many commits it is behind. The `github` extension holds all release state in GitHub, so you do not operate a release server. [Releases](docs/concepts/releases.md)

### Extensions

Built-in extensions read Cargo, uv, and JavaScript projects, and release Pulumi projects. The `github` extension holds the releases and generates the workflows, so a different forge needs only a different extension. A local extension adds a different language with one file in `.urepo/extensions/`. [Extensions](docs/concepts/extensions.md)

Every command prints text, or one JSON document with `--json`. [Commands](docs/reference/cli.md)

## Documentation

- [Documentation map](docs/README.md): every page, in the order to read them.
- [Tutorial](docs/tutorial.md): make the `tally` workspace from an empty folder.
- [Commands](docs/reference/cli.md) and [configuration](docs/reference/config.md): every command, flag, and key.
- [Architecture](docs/internals/architecture.md), [testing](docs/internals/testing.md), and [releases of urepo](docs/internals/releases.md): the design, the tests, and the releases of urepo itself, for contributors.

### Examples

| Example | Shows |
| --- | --- |
| [`tally`](examples/tally) | Three projects with `inputs`, `outputs`, `after`, `cache = false`, early cutoff, and a root task |
| [`release`](examples/release) | Three environments, and a release that prepares its checkout, prints a plan, and runs on its own runner |
