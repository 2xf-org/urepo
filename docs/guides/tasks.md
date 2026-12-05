# Tasks

A task is a command of a project, such as `a:test`. urepo runs a task again only when something that it reads changed. Each time, it shows the reason.

## Run tasks

```sh
urepo run a:test             # the test task of project a
urepo run a                  # every check task of project a
urepo run test               # the test task of every project below this folder
urepo run                    # every check task, as the pull request runs them
urepo run a:test b:test      # two tasks
urepo run a:test -- -k tax   # arguments for the command of the task
urepo run a:test --watch     # run again each time a file changes
```

`--all` runs the tasks that are cached too.

When a word is the name of a project and of a task, urepo does not guess:

```text
$ urepo run docs
docs is a project and a task
  fix: urepo run docs: for every check task of the project docs, or urepo run :docs for the task docs in every project
```

A word before the colon is a project. A word after the colon is a task.

## The tasks of a language

Each language gives its projects their tasks:

| Language | Tasks |
| --- | --- |
| Rust | `build`, `test`, `lint`, `format` |
| Python | `test` when pytest is in its lock, and `lint` and `format` when ruff is |
| JavaScript | Each script of `package.json` |

A script named `test:unit` is the task `test.unit`. A folder whose `package.json` has `workspaces`, or that has `pnpm-workspace.yaml`, is the root of a workspace and not a project.

To change a task for every project of a language, write a `[lang.<name>.task]` table:

```toml
[lang.python.task]
test = "uv run --locked pytest -q"
```

To add or change a task of one project, write a `[project.<name>.task]` table:

```toml
[project.a.task]
migrate = "uv run alembic upgrade head"

[project.a.task.test]
run    = "uv run --locked pytest"
shards = 2
```

`format = false` in `[project.<name>.task]` removes a task that the language gives. A task is a command, a list of commands, or a table. [The file](../reference/file.md#tasks) lists each key of a task table.

## Order

`after` names the tasks that finish first:

- `build`: the task `build` of the same project.
- `^build`: the task `build` of each project that this project needs.
- `d:build`: the task `build` of the project `d`.

The `build` task of a language has `after = ["^build"]`. Its `test` task has `after = ["^test"]`. Other tasks wait for nothing, unless they name a task in `after`.

When a task fails, urepo shows the end of its output. It skips the tasks that wait for it:

```text
$ urepo run test
d:test   failed    4s   prices.py changed
a:test   skipped        d:test failed
b:test   skipped        d:test failed
c:test   cached

d:test failed:
  FAILED tests/test_prices.py::test_total - assert 3 == 4
```

## When a task runs again

A task reads its command, its files, the files of the projects that it needs, and its tools and variables. It also reads the results of the tasks that it waits for. When one of these changes, the task runs again:

| What changed | The reason |
| --- | --- |
| A file that the task reads | `prices.py changed` |
| A file of a project that it needs, or the result of a task there | `needs d` |
| The result of a task that it waits for in its own project | `after c:build` |
| The command of the task | `command changed` |
| Another key of the task, such as `outputs` | `outputs changed` |
| The version of a tool | `node 24.18.0 is new` |
| A tool that is no longer pinned | `tools changed` |
| A variable in `env` | `DATABASE_URL changed` |
| The program of a pinned tool, at the same version | `python changed` |
| Nothing, but an older urepo made the result | `urepo is new` |
| The operating system or the processor | `linux-x86_64 is new` |
| Nothing, but you asked for `--all` | `--all` |
| Nothing, but the task never ran | `first run` |
| Nothing, but its result is not in the cache | `no cached result` |
| Nothing, but an output holds a file that urepo did not put there | `dist/notes.txt is not from this task` |
| Nothing, and urepo does not cache the task | `runs each time` |

When urepo cannot tell what a task reads, it runs the task. No path of a machine is part of what a task reads. So a result made in CI shows `cached` on a laptop with the same files, tools, and platform.

`--dry-run` shows what would run, and why:

```text
$ urepo run test --dry-run
d:test   would run   prices.py changed
a:test   would run   needs d
b:test   would run   needs d
c:test   cached
```

## Check tasks

`tasks` in `[check]` names the tasks that a pull request must pass:

```toml
[check]
tasks = ["build", "test", "lint"]
```

`urepo run` with no task runs all of them. So one command on your machine does what the check does. Other tasks, such as `dev` or `migrate`, run in CI only when a check task waits for them.

urepo caches a task when:

- It is a check task.
- A check task waits for it.
- It has `outputs`.

urepo runs every other task each time that you ask for it. A task that failed is never cached.

Two kinds of task are cached on your machine only, so CI runs them each time:

- A task with `secrets`.
- A task that a check task waits for, when it is not a check task and has no `outputs`.

## Outputs

`outputs` names the files that a task writes. urepo keeps them with the result, and restores them when the task is cached. A table without `run` changes a task that the language gives:

```toml
[project.c.task.build]
outputs = ["dist"]
```

- An output is a path inside the folder of its project. It is not the folder itself.
- An output holds no folder of another project, and lies in no folder of another project.
- urepo never deletes or overwrites a file that it did not write.
- When an output holds a file that urepo cannot explain, urepo runs the task. The reason names the file.
- An output that holds a file that git tracks fails the task before it runs.
- A task of the same project reads the outputs of a task only when it names that task in `after`.

## Inputs

By default, a task reads the files of its project and of the projects that it needs. `inputs` adds files. Each entry is a path or a pattern with `*` and `**`, from the folder of the project. A leading `/` starts at the root of the repository, and a leading `!` leaves files out. A folder means each file below it. A file that git ignores, or a folder at the root that is not a project, is an input only when `inputs` names it. `urepo list a` shows what each task of `a` reads from outside `a`:

```toml
[project.a.task.test]
inputs = ["fixtures/**", "!fixtures/big/**"]
```

## Variables

A task starts with an empty environment, so it gives the same result on every machine. It gets only the variables that the file names:

```toml
passthrough = ["CI", "DOCKER_HOST"]

[env]
ACME_ENVIRONMENT = "test"

[project.a.task.test]
run     = "uv run --locked pytest"
env     = ["DATABASE_URL"]
secrets = ["PAYMENTS_TOKEN"]
```

| Key | The task gets | A new value runs the task again |
| --- | --- | --- |
| `[env]` | The values in the table | Yes |
| `env` | The named variables of your shell | Yes |
| `secrets` | The named variables of your shell, hidden in the output | No |
| `passthrough` | The named variables of your shell, in every task | No |

## Dependencies

Before the first task of a project runs, urepo installs the dependencies of its workspace, such as with `npm ci` or `uv sync --frozen`. It installs them again only when a manifest or the lockfile changes, or when a folder of the install, such as `node_modules`, is gone.

`urepo run` shows the install only when it fails:

```text
$ urepo run test
d:test   failed    4s   pyproject.toml changed
a:test   skipped        d:test failed
b:test   skipped        d:test failed
c:test   cached

d:test failed:
  uv sync --frozen failed in d:
  error: No solution found when resolving dependencies: Because there is no version of tax-rates==9.9 and d depends on tax-rates==9.9, we can conclude that d's requirements are unsatisfiable.
```

Setup that only one project needs, such as a browser for its tests, is a task. Name it in `after` of the `test` task.

## Flaky tests

`retries` runs a task again when it fails. The summary shows a task that passed only on a retry:

```text
$ urepo run test
d:test   ran      4s   prices.py changed, passed on retry 1
a:test   ran      9s   needs d
b:test   ran      8s   needs d
c:test   cached
```

## The cache

urepo keeps each result in `~/.urepo/cache` on your machine, and makes the cache smaller when necessary. To share results between CI and every laptop, see [CI](ci.md#share-the-cache-with-a-bucket).
