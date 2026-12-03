# Commands

Every command follows `urepo <group> <action> [target] [flags] [-- arguments]`. Two shortcuts exist: `urepo run` aliases `urepo task run`, and `urepo up` aliases `urepo stack up`.

| Group | Actions |
| --- | --- |
| [`task`](#task) | `run`, `list`, `why`, `graph` |
| [`stack`](#stack) | `up`, `down`, `status`, `logs` |
| [`project`](#project) | `list`, `show` |
| [`tool`](#tool) | `list`, `install`, `lock`, `run`, `shell` |
| [`release`](#release) | `status`, `plan`, `request`, `approve`, `list` |
| [`store`](#store) | `status`, `clean` |
| [`config`](#config) | `init`, `show`, `check` |
| [`ci`](#ci) | `jobs`, `run`, `result`, `request`, `apply`, `canary` |

## Global flags, output, and exit statuses

Global flags work before or after any subcommand:

| Flag | Effect |
| --- | --- |
| `--json` | Prints one JSON view (`"v": 1` first) on stdout and progress on stderr; errors also emit `{"v": 1, "error": "..."}` on stdout |
| `--dry-run` | Previews actions without changing files, stores, or remote state |
| `-C <folder>` | Runs as if invoked in `<folder>` |
| `--quiet` | Prints only failures |
| `--yes` | Answers every confirmation prompt with `yes` |

Standard output receives the command view (text or JSON); standard error receives live task progress and prefixed output.

| Exit status | Meaning |
| --- | --- |
| 0 | Succeeded |
| 1 | A task failed or was blocked |
| 2 | Invalid arguments or configuration |
| 3 | A release is held by a gate |
| 4 | Internal, subprocess, or network failure |

`urepo tool run` exits with the invoked program's own exit status.

## task

### `urepo task run <task> [target] [-- arguments]`

Runs `<task>` in every selected project that defines it after its `after` prerequisites, restoring outputs from the store on cache hits. Names or addresses joined by commas run together in one run: `urepo run format,lint,test hub`. Alias: `urepo run`.

Flags: `--all` ignores the store and reruns every task (still recording successes); `--fail-fast` stops scheduling after the first failure and marks remaining tasks `blocked`; arguments after `--` append to the last command and mark the run partial (nothing recorded).

`--json`: `v`, `dry_run`, `partial`, `tasks`, `outcome`, `remote_problems`.

### `urepo task list [target]`

Lists tasks with their description, supplier, and local state (`current`, `stale`, `waiting`, `failed`, or `not applicable`). Reads only the local store.

`--json`: `v`, `tasks`.

### `urepo task why <project:task>`

Compares a task's current key document against its last local run and lists changed key fields and modified files, or shows the satisfying store record.

`--json`: `v`, `task`, `state`, `reason`, `key`, `record`, `failure`, `previous`, `changes`, `files`.

### `urepo task graph [target]`

Lists tasks in topological order with `selected` and `after` columns.

`--json`: `v`, `nodes`, `edges`.

## stack

Stack commands require the `compose` extension and Docker Compose.

### `urepo stack up [project]` and `urepo up [project]`

Starts the stacks of `<project>` and of every project it `requires` with one `docker compose up --wait` in the worktree's Compose project, then follows their logs. It first checks that no other program holds one of their ports.

`--json`: `v`, `dry_run`, `worktree`, `block`, `ports`, `projects`, `command`, `failure`, `follow`.

### `urepo stack down [project]`

Stops the stacks of a project and the projects it requires, or every stack of the current worktree, with one `docker compose down`. Pass `--volumes` to remove volumes after confirmation.

`--json`: `v`, `dry_run`, `worktree`, `volumes`, `projects`, `command`.

### `urepo stack status`

Shows the running services of the worktree's Compose project (`service`, `state`, `health`, `address`).

`--json`: `v`, `worktree`, `services`.

### `urepo stack logs <project>`

Follows the log stream of a project's stack and the stacks it requires.

`--json`: `v`, `dry_run`, `project`, `command`, `ending`.

## project

### `urepo project list`

Lists every discovered project with `project`, `path`, and `origin`.

`--json`: `v`, `projects`.

### `urepo project show <project>`

Displays a project's dependencies, dependents, `requires`, tasks, tools, stack, and release tables.

`--json`: `v`, `path`, `extensions`, `project`, `dependencies`, `dependents`, `tools`.

## tool

### `urepo tool list`

Displays workspace tool pins and each project's resolved versions, marking project overrides.

`--json`: `v`, `root`, `projects`, `empty`.

### `urepo tool install`

Downloads, checks against `.urepo/urepo.lock`, and unpacks every tool for the host platform. It never writes the lock: a tool the lock lacks is an error that says to run `urepo tool lock`. Each row is `installed`, `already installed`, or `would install`. `urepo task run`, `urepo tool run`, and `urepo tool shell` install a locked tool they need the same way, so you rarely run this yourself.

`--json`: `v`, `platform`, `dry_run`, `tools` (each `tool`, `version`, `outcome`, `url`, `hash`, `folder`), `empty`.

### `urepo tool lock`

Records the archive of every pinned tool (the root's and each project's `[tools]`) for every platform its catalog entry or tool file defines in `.urepo/urepo.lock`, with its URL and SHA-256 checksum. The checksum comes from the vendor's published checksum file; a tool without one is downloaded and hashed. For Python, it first finds the newest python-build-standalone release that holds the version and records its tag. Nothing is unpacked. An entry already locked at the same URL is kept without a download, and an entry no pin resolves is dropped. Each row is `locked`, `already locked`, `would lock`, `dropped`, or `would drop`. When a download fails, the archives already read are still recorded and the command exits 4. This is the only command that writes the lock.

`--json`: `v`, `dry_run`, `tools` (each `tool`, `version`, `platform`, `outcome`, `url`, `hash`), `empty`.

### `urepo tool run -- <command>`

Runs `<command>` in the current folder with the current project's locked tools first on `PATH` and the caller's environment. In a folder no project owns, such as a workspace root that is not a project, the root file's `[tools]` apply.

### `urepo tool shell [--shell posix|fish|powershell]`

Prints shell commands that put the current project's locked tools first on `PATH`, or the root file's `[tools]` in a folder no project owns.

`--json`: `v`, `shell`, `tools`, `paths`, `lines`, `empty`.

## release

Release commands read GitHub and require `GITHUB_TOKEN` or `GH_TOKEN`.

### `urepo release status [project]`

Displays live commits, desired commits, holding gates, and any contract disagreements across environments.

`--json`: `v`, `rows`, `groups`, `disagreements`.

### `urepo release plan <project@environment> [--commit <commit>] [--instance <name>]`

Computes the target commit, intermediate commits, rollout steps, joint-release partners, unaffected projects, and gate verdicts. Exits 3 when held by a gate.

`--json`: `v`, `project`, `environment`, `target`, `instances`, `commits`, `unaffected`, `gates`, `joint`, `held`.

### `urepo release request <project@environment> [--with <project>]... [--commit <commit>] [--override <gate>]... [--reason <text>]`

Dispatches the release workflow to record a request. `--with` names a partner to release at the same commit, such as one a contract binds. `--override` waives `after`, `window`, or `contract` (requiring `--reason`).

`--json`: `v`, `dry_run`, `inputs`.

### `urepo release approve <project@environment> [--with <project>]...`

Dispatches the release workflow to record your approval of the newest request, and of each partner's newest request, which must be for the same commit.

`--json`: `v`, `dry_run`, `inputs`.

### `urepo release list <project@environment> [--instance <name>]`

Lists past GitHub deployment records (`id`, `instance`, `commit`, `state`, `updated`).

`--json`: `v`, `project`, `environment`, `releases`.

## store

### `urepo store status`

Reports the local store path, bytes used against `keep`, entry counts, and remote store reachability, or that `UREPO_STORE_REMOTE=off` turned the remote store off.

`--json`: `v`, `local`, `remote`.

### `urepo store clean [--all]`

Evicts least-recently-used local entries down to `[store] keep`, or removes all local entries with `--all`.

`--json`: `v`, `dry_run`, `scope`, `keep`, `bytes_before`, `bytes_after`, `dropped`, `blobs`.

## config

### `urepo config init [--name <name>] [--store-keys]`

Detects built-in extensions and creates `.urepo/urepo.toml`, `.urepo/extensions/`, `.urepo/.gitignore`, and `.github/workflows/{check,release}.yml` without overwriting existing files. The workflows reach the store's bucket by assuming AWS IAM roles; with `--store-keys` they read static keys from secrets instead (see [Static keys instead of roles](../guides/ci.md#static-keys-instead-of-roles)), and the command lists the GitHub environments to create before the check workflow runs.

`--json`: `v`, `dry_run`, `folder`, `name`, `detected`, `entries`, `github_setup`.

### `urepo config show`

Displays the resolved workspace, environments, extensions, and projects.

`--json`: `v`, `workspace`, `extensions`, `releases`, `projects`.

### `urepo config check [--strict]`

Validates configuration files, graph, tools, lock file, Dockerfiles, store configuration, and, in a workspace with environments or the `github` extension, GitHub release conditions. Exits 2 on any problem; `--strict` counts unchecked items as problems.

`--json`: `v`, `problems`, `unchecked`, `strictness`, `files`, `checks`.

## ci

Commands invoked by the generated GitHub Actions workflows (see [Continuous integration](../guides/ci.md)).

### `urepo ci jobs`

Plans the matrix of stale `<project>+<runner>` jobs, a `<project>:<task>+<runner>` job for each stale task with `exclusive = true`, and contract compatibility jobs on `main`, appends `jobs=<json>` to `GITHUB_OUTPUT` when set, and writes the plan to the trail: the job's prefix of the remote store, or `.urepo/local/trail` under the workspace root when no remote store is in use. Under GitHub Actions it refuses to run with a remote store in use and an event that gives the job no prefix to write to.

`--json`: `v`, `jobs`, `github_output`.

### `urepo ci run <job>`

Re-evaluates staleness for the job (`<project>+<runner>`, `<project>:<task>+<runner>`, or a contract check), runs remaining stale tasks, and writes a job summary to the trail, as `urepo ci jobs` does with its plan.

`--json`: `v`, `id`, `project`, `runner`, `run`.

### `urepo ci result`

Aggregates the plan and job summaries from the trail (the job's prefix of the remote store, which then needs an event that gives one, or `.urepo/local/trail` when no remote store is in use), updates the pull request comment when the event is a pull request that writes to `pr/<number>`, and exits 1 if any task failed or any planned job left no summary.

`--json`: `v`, `outcome`, `ran`, `current`, `failures`, `environments`, `pull_request`, `comment`.

### `urepo ci request`

In the release workflow, records the request or the approval that the `workflow_dispatch` event at `GITHUB_EVENT_PATH` asks for: one GitHub deployment per project it names, once the run (`GITHUB_RUN_ID`) vouches for it. A request's plan runs neither `prepare` nor the `plan` command, so it runs no code of the commit; an approval is refused from an account `approvers` does not name.

`--json`: `v`, `dry_run`, `records`, `written`, `plan`.

### `urepo ci apply [project@environment] [--list]`

Reconciles one pending release (exiting 0 if live or applied, 1 on failure, 3 if held). With `--list`, outputs pending releases with their concurrency groups and runner labels, and appends `releases=<json>` to `GITHUB_OUTPUT`; each entry holds `project`, `env`, `id`, `group`, `projects`, and `runner`.

`--json`: `v`, `dry_run`, `release` (or `v`, `releases`, `github_output` with `--list`).

### `urepo ci canary`

Reruns every cached task ignoring the store, deletes any record whose outputs or exit status disagree, and exits 1 on disagreement.

`--json`: `v`, `tasks`, `outcome`, `remote_problems`.

## The full-screen view

Running `urepo` without arguments on a terminal opens a three-pane view showing tasks, live task output, and release status. The view draws at once and fills in the state of each task once it has read them. An address too long for the tasks pane loses its start to `…`, and the release pane is only as tall as its lines, up to two fifths of the screen. Without a terminal, `urepo` prints help and exits 2.

Keys: `up`/`down`/`k`/`j` move selection or scroll, `enter`/`r` runs the selected task, `a` runs every listed stale task without `confirm`, `tab` switches panes, and `q`/`esc`/`Ctrl-C` exits. `/` starts a filter: the tasks pane then lists only tasks whose address contains what you type, `enter` keeps the filter, and `esc` clears it. With no filter, `esc` exits. Keys work while the states are being read.

## `urepo-import`

`urepo-import` is a command of its own, installed with `cargo install --locked urepo-import` and not part of the `urepo` binary or its release archives. It takes `--json`, `--dry-run`, `-C <folder>`, and `--quiet` as `urepo` does, and ends with the same exit statuses.

### `urepo-import mise`

Translates the `mise.toml` of the workspace and of each project folder that holds one into `.urepo/urepo.toml` and project files in place, without editing any `mise.toml`. See [Moving from mise](../guides/mise.md).

`--json`: `v`, `dry_run`, `tools`, `variables`, `tasks`, `files`, `ignored`, `renames`, `summary`.
