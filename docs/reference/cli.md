# Commands

This page lists each command of urepo, with its flags, its exit statuses, and the fields of its JSON view. A command has the form `urepo <group> <action> [target] [flags] [-- arguments]`.

| Group | Actions |
| --- | --- |
| top level | [`install`](#urepo-install---dry-run), [`exec`](#urepo-exec-command-urepo-x) (`x`), [`activate`](#urepo-activate-zshbashfish), `run`, `up` |
| [`task`](#task) | `run`, `list`, `why` |
| [`stack`](#stack) | `up`, `down`, `status`, `logs` |
| [`project`](#project) | `list`, `show` |
| [`tool`](#tool) | `list`, `lock`, `shell` |
| [`release`](#release) | `status`, `plan`, `request`, `list` |
| [`store`](#store) | `status`, `clean` |
| [`config`](#config) | `init`, `workflows`, `show`, `check` |
| [`ci`](#ci) | `jobs`, `run`, `apply` |

`urepo run` is the short form of `urepo task run`. `urepo up` is the short form of `urepo stack up`. `urepo x` is the short form of `urepo exec`. `urepo` without a command prints its help and exits with status 0.

## Flags, output, and exit statuses

### Global flags

These flags work before or after any command:

| Flag | Effect |
| --- | --- |
| `--json` | Prints one JSON view on standard output, with `"v": 1` first. The progress goes to standard error. An error also prints `{"v": 1, "error": "..."}` on standard output |
| `-C <folder>` | Runs as if urepo started in `<folder>` |

Two more flags come after the commands that take them:

| Flag | Effect | Commands |
| --- | --- | --- |
| `--dry-run` | Shows what the command would do, and changes no files, stores, or remote state | Each command that changes something: `task run`, `stack up`, `stack down`, `install`, `tool lock`, `store clean`, `config init`, `config workflows`, `release request`, `ci apply` |
| `--yes` | Answers each confirmation with `yes` | Each command that can ask: `task run`, `stack down`, `release plan`, `ci apply` |

### Output

Standard output gets the view of the command, as text or JSON. Standard error gets the progress of each command that runs tasks: `task run`, `run`, `ci run`, `release plan`, and `ci apply`.

The progress has two forms:

- When standard output and standard error are both a terminal, each line that a task writes shows when the task writes it. The line comes after the task address and ` | `. A line shows when each task ends.
- In all other cases, such as a pipe, a file, or CI, the progress is plain lines, without color or cursor movement. urepo writes `<task>  started` when the commands of a task start. It writes `<task>  <state>  <time>` when the task ends, followed by each line that the task wrote, after `<task> | `. Thus the lines of tasks that run at the same time never mix.

When `GITHUB_ACTIONS` is `true`, urepo folds the output of each task in a `::group::`. The end line of the task is the title of the group, and `::endgroup::` closes it.

### Signals

urepo stops when it gets `SIGINT` or `SIGTERM`. On Windows, these are Ctrl-C and Ctrl-Break. When tasks run, urepo does these steps:

1. It stops the processes of each running task.
2. When the progress is plain lines, it writes `<task>  did not finish`, followed by the output that the task wrote before it stopped.
3. It prints `error: SIGTERM stopped the run while these tasks were running: <tasks>`.
4. It exits with the status of the signal.

A signal when no task runs stops the command in the same way, with `urepo: stopped by <signal>`. A second signal stops `urepo` immediately.

### Exit statuses

| Exit status | Meaning |
| --- | --- |
| 0 | The command succeeded |
| 1 | A task failed or was blocked |
| 2 | The arguments or the configuration are not valid |
| 3 | `urepo release plan` found a gate that holds the release |
| 4 | An internal, subprocess, or network failure occurred |
| 130 | `SIGINT` (Ctrl-C) stopped the command |
| 143 | `SIGTERM` (Ctrl-Break on Windows) stopped the command |

`urepo exec` exits with the exit status of the program that it ran.

## Work in the workspace

These commands install the pinned tools, and give them to your shell and to the programs that you start. [Tools](../concepts/tools-and-stacks.md#tools) tells how the tools work.

### `urepo install [--dry-run]`

Downloads each locked tool for this platform, checks it against `.urepo/urepo.lock`, and unpacks it.

- The command never writes the lock. A tool that the lock does not have is an error, which tells you to run `urepo tool lock`.
- Each row is `installed`, `already installed`, or `would install`.
- `urepo task run`, `urepo exec`, and `urepo tool shell` install a locked tool that they need in the same way. Thus a new clone needs `urepo install` only to get all tools at one time.

`--json`: `v`, `platform`, `dry_run`, `tools` (each `tool`, `version`, `outcome`, `url`, `hash`, `folder`), `empty`.

### `urepo exec <command>...` (`urepo x`)

Runs `<command>` in the current folder with the environment of the caller. The locked tools of the current project come first on `PATH`. The command exits with the status of the program.

- Examples: `urepo x pnpm add zod`, `urepo x cargo test -p core`.
- Put `--` before the program when urepo could read its flags as flags of urepo.
- In a folder that no project owns, such as a workspace root that is not a project, the `[tools]` of the root file apply.

### `urepo activate <zsh|bash|fish>`

Prints a hook for the profile of the shell. The hook keeps the tools of the project of the current folder first on `PATH`, as `mise activate` does.

- When the folder changes, the hook removes the folders of urepo tools from `PATH`. Then it adds the tools of the project of the new folder with `urepo tool shell`.
- Outside a workspace, the hook adds no tools.
- The command itself needs no workspace.

```bash
eval "$(urepo activate zsh)"     # ~/.zshrc
eval "$(urepo activate bash)"    # ~/.bashrc
urepo activate fish | source     # ~/.config/fish/config.fish
```

`--json`: `v`, `shell`, `script`.

## task

### `urepo task run <task> [target] [-- arguments]`

Runs `<task>` in each selected project that has it. The tasks in `after` run first. When the store has a record, urepo restores the outputs and does not run the task. Short form: `urepo run`.

- Names or addresses with commas between them run together in one run: `urepo run format,lint,test hub`.
- `--all` ignores the store and runs each task again. urepo still records each success.
- `--fail-fast` stops the run at the first failure, and marks the remaining tasks `blocked`.
- Arguments after `--` go at the end of the last command. The run is then partial, and urepo records nothing.

`--json`: `v`, `dry_run`, `partial`, `tasks`, `outcome`, `remote_problems`.

### `urepo task list [target]`

Lists the tasks with these columns:

- `task` and `description`.
- `state`: `current`, `stale`, `waiting`, `failed`, or `not applicable`, from the local store only.
- `ci`: `cached` when continuous integration runs the task and records the result. `uncached` when it runs the task in each check, because the task has `cache = false`. `no` when `urepo ci jobs` never plans the task. See [Which tasks run, and where](../guides/ci.md#which-tasks-run-and-where).
- `supplier`: the extension that supplies the task, or `explicit`.
- `after`: the tasks that the task waits for.

`--json`: `v`, `tasks` (each `task`, `description`, `supplier`, `after`, `ci`, `cache`, `state`, `reason`). `ci` and `cache` are booleans.

### `urepo task why <project:task>`

Compares the current key document of a task with the document of its last run on this machine. It lists the key fields and the files that changed, or it shows the store record that makes the task current.

`--json`: `v`, `task`, `state`, `reason`, `key`, `record`, `failure`, `previous`, `changes`, `files`.

## stack

The stack commands need Docker Compose.

### `urepo stack up [project]` and `urepo up [project]`

Starts the stacks of `<project>`, and of each project that it `requires`, with one `docker compose up --wait` in the Compose project of the worktree. Then it follows their logs. Before it starts, it makes sure that no other program uses one of their ports.

`--json`: `v`, `dry_run`, `worktree`, `block`, `ports`, `projects`, `command`, `failure`, `follow`.

### `urepo stack down [project]`

Stops the stacks of a project and of the projects that it requires, with one `docker compose down`. Without a project, it stops every stack of the current worktree. `--volumes` also deletes the volumes, after a confirmation.

`--json`: `v`, `dry_run`, `worktree`, `volumes`, `projects`, `command`.

### `urepo stack status`

Shows the running services of the Compose project of the worktree, with `service`, `state`, `health`, and `address`.

`--json`: `v`, `worktree`, `services`.

### `urepo stack logs <project>`

Follows the logs of the stack of a project and of the stacks that it requires.

`--json`: `v`, `project`, `command`, `ending`.

## project

### `urepo project list`

Lists each project with `project`, `path`, and `origin`.

`--json`: `v`, `projects`.

### `urepo project show <project>`

Shows the dependencies, dependents, `requires`, tasks, tools, stack, and release tables of a project.

`--json`: `v`, `path`, `extensions`, `project`, `dependencies`, `dependents`, `tools`.

## tool

### `urepo tool list`

Shows the tool pins of the workspace and the version that each project gets. It marks the versions that a project file sets.

`--json`: `v`, `root`, `projects`, `empty`.

### `urepo tool lock`

Writes `.urepo/urepo.lock` for each tool that the root file or a project file pins. The lock holds the archive of each platform that the catalog entry or the tool file defines. Each entry has the URL and the SHA-256 checksum of the archive.

- The checksum comes from the checksum file of the vendor. When the vendor has no such file, the command downloads the archive and hashes it.
- For Python, the command first finds the newest python-build-standalone release that has the version, and records its tag.
- The command unpacks nothing. It keeps an entry that is already locked at the same URL, without a download. It removes an entry that no pin uses.
- Each row is `locked`, `already locked`, `would lock`, `dropped`, or `would drop`.
- When a download fails, the command still records the archives that it read, and exits with status 4.

This is the only command that writes the lock. Other commands refuse a lock in an old format, such as a lock with the `b3:` checksums of an older urepo. They report such a lock in one line that tells you to run this command. This command reads such a lock as empty and replaces it.

`--json`: `v`, `dry_run`, `tools` (each `tool`, `version`, `platform`, `outcome`, `url`, `hash`), `empty`.

### `urepo tool shell [--shell posix|fish|powershell]`

Prints the shell commands that put the locked tools of the current project first on `PATH`. In a folder that no project owns, it uses the `[tools]` of the root file.

`--json`: `v`, `shell`, `tools`, `paths`, `lines`, `empty`.

## release

The release commands read the releases through the `github` extension, and need `GITHUB_TOKEN` or `GH_TOKEN`. [Releases](../concepts/releases.md) tells how releases work.

### `urepo release status [project]`

Prints a row for each project and environment. The row shows the live commit, the desired commit, and the account that asked for it. It also shows the gate or the failed attempt that holds the release.

The `behind` column counts the commits of the main branch after the live commit that change a project that the release ships. It names each such project outside the folder of the release in parentheses, as in `1 (packages/shared)`. urepo counts the commits in the git history of the clone. See [Which releases are behind](../concepts/releases.md#which-releases-are-behind).

`--json`: `v`, `rows`. Each row has `project`, `environment`, `live`, `behind`, `changed`, `desired`, `requested_by`, `held_by`, and `reason`.

### `urepo release plan <project@environment> [--commit <commit>]`

Runs `prepare` in a checkout of the target commit, then the `plan` command. It prints the target commit, the live commit, the commits between them, the steps of the plan, and each gate. The default target is the commit that is live in the preceding environment. It exits with status 3 when a gate holds the release.

`--json`: `v`, `project`, `environment`, `target`, `live`, `steps`, `commits`, `gates`, `held`.

### `urepo release request <project@environment> [--commit <commit>] [--override after --reason <text>]`

Requests one release on the main branch. With `all@<environment>` as the target, it requests each release of that environment. The `github` extension dispatches the release workflow, and that run is the request.

- `--commit` must be a commit of the main branch. The default is the commit that is live in the preceding environment.
- `--override after` waives the gate `after`, and needs `--reason`.
- `--dry-run` prints the request and its name, and requests nothing.

`--json`: `v`, `dry_run`, `request` (with `project`, `environment`, `commit`, and `override`), `name`.

### `urepo release list <project@environment>`

Lists the deployments that recorded the attempts to release the project in the environment, newest first: `id`, `commit`, `created`, `state`, and `request`. The state is `success`, `failure`, or empty for a status that urepo does not write.

`--json`: `v`, `project`, `environment`, `releases`.

## store

### `urepo store status`

Shows the path of the local store, the bytes that it uses against `keep`, and the number of entries. It also shows if urepo can reach the remote store, or that `UREPO_STORE_REMOTE=off` turned the remote store off.

`--json`: `v`, `local`, `remote`.

### `urepo store clean [--all]`

Deletes the least recently used local entries, down to `[store] keep`. `--all` deletes all local entries.

`--json`: `v`, `dry_run`, `scope`, `keep`, `bytes_before`, `bytes_after`, `dropped`, `blobs`.

## config

### `urepo config init [--name <name>] [--store-keys]`

Makes `.urepo/urepo.toml`, `.urepo/.gitignore`, and `.github/workflows/check.yml`. It does not overwrite a file that exists, and it refuses a folder that is a workspace.

- `--name` sets the name of the workspace. The default is the name of the folder.
- The workflow gets access to the bucket of the store with AWS IAM roles. With `--store-keys`, the command writes `[store] credentials = "keys"`, and the workflow reads static keys from secrets. See [With static keys](../guides/ci.md#with-static-keys).
- The command tells you to create the GitHub environment `main` before the check workflow writes to the store.

`--json`: `v`, `dry_run`, `folder`, `name`, `entries`, `setup`.

### `urepo config workflows [--dry-run]`

Writes `.github/workflows/check.yml` and `.github/workflows/release.yml` from the configuration. It writes `release.yml` only when the root file has an environment. It replaces a file that differs, and prints `created`, `updated`, or `unchanged` for each file. See [Generated workflows](../guides/ci.md#generated-workflows).

- `--dry-run` prints what the command would do, and writes nothing.
- The command exits with status 2 when `.urepo/github/steps.yml` or `.urepo/github/env.yml` is not YAML of the correct kind.

`--json`: `v`, `dry_run`, `entries` (each with `path` and `action`).

### `urepo config show`

Shows the header of the workspace: its name, the pinned `urepo`, the store, and the environments. `urepo project list`, `urepo project show`, and `urepo task list` show the rest.

`--json`: `v`, `name`, `urepo`, `store`, `environments`.

### `urepo config check`

Checks the configuration files, the graph, the tools, the lock file, and the generated workflows. It reads only the workspace, and never the network. The `generated` check fails when a workflow file differs from the file that `urepo config workflows` writes (see [The drift check](../guides/ci.md#the-drift-check)). The graph check also finds each task that names a `runner` that continuous integration never uses (see [Continuous integration](../guides/ci.md#which-tasks-run-and-where)). `urepo store status` asks the remote store. Each check passes or fails. The command exits with status 2 when it finds a problem.

`--json`: `v`, `problems`, `files`, `checks`.

## ci

Commands invoked by the generated GitHub Actions workflows (see [Continuous integration](../guides/ci.md)). `urepo --help` does not list the group; `urepo ci --help` does.

### `urepo ci jobs`

Lists one job for each runner label and group that has a stale task. A group is the first segment of a project name, followed by `/<job>` for a task that sets `job`. urepo keys each task for the platform of its runner. When `GITHUB_OUTPUT` is set, urepo appends `jobs=<json>` to it, a list of objects with `runner` and `group`. Exits 2 when no platform is known for the runner label of a task, and names each such task.

`--json`: `v`, `jobs` (each with `runner`, `group` and `stale`), `github_output`.

### `urepo ci run <runner> <group>`

Checks again which tasks are stale. Then runs each stale task of the group on the runner label, and the tasks that they wait for. When `GITHUB_STEP_SUMMARY` is set, urepo appends a table of the tasks to it. Exits 1 when a task fails. Exits 2 when no task of the group runs on the label. In GitHub Actions, also exits 2 when the platform of the machine is not the platform of the tasks.

`--json`: `v`, `runner`, `group`, `run`, `step_summary`.

### `urepo ci apply [project@environment] [--list [--request <target>]]`

Applies one release: reads its desired and live commits and its gates again, runs `prepare` and `apply` in a checkout of the desired commit, and writes a deployment with the status `success` or `failure`. Exits 0 when the release is applied, live, held by a gate or a failed attempt, or has nothing desired, and 1 when `prepare` or `apply` fails.

With `--list`, the command prints the releases whose desired commit is not live, whose gates pass, and that no failed attempt holds.

- It appends `releases=<json>` to `GITHUB_OUTPUT`. Each entry holds `project`, `env`, `id`, `group` (`urepo-<env>-<project>`), and `runner`.
- With `GITHUB_STEP_SUMMARY` set, it appends the table of `urepo release status`, and the reason for each held release.
- `--request <target>` names the request that started the job, as `project@environment` or `all@environment`. The command then exits with status 3 when a gate or a failed attempt holds a release of that request. It also exits with status 3 when a request for one project desires nothing. It prints the reason and the next step, and it lists the other releases.

`--json`: `v`, `dry_run`, `release` (or `v`, `releases`, `held`, `status`, `refused`, `github_output`, `step_summary` with `--list`).
