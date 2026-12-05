# Commands

urepo has eight commands. Each command does one job. This page shows the help of each command, and the exit codes.

```text
$ urepo help
Test and deploy the projects of a repository.

Usage: urepo <command> [options]

Commands:
  run       Run tasks, and skip what did not change
  list      Show projects and tasks
  up        Start local services
  down      Stop local services
  deploy    Deploy a project to an environment
  init      Set up urepo in a repository
  install   Install the pinned tools
  check     Check the configuration

Options:
  --json       Print the result as JSON
  -h, --help   Show help
  --version    Show the version

Run 'urepo <command> --help' for one command.
```

## Exit codes

| Code | Meaning |
| --- | --- |
| `0` | The command did what you asked |
| `1` | urepo refused the command, a task or a deploy failed, or `urepo check` found a problem |
| `2` | The command line is wrong, or a file breaks a rule |

An error says what is wrong and where. Its `fix:` line gives the command or the line that corrects it.

## JSON

`--json` prints the same result as JSON:

```text
$ urepo run test --json
{
  "tasks": [
    {"task": "c:test", "state": "ran", "seconds": 3, "reason": "index.html changed"},
    {"task": "a:test", "state": "cached", "seconds": null, "reason": null},
    {"task": "b:test", "state": "cached", "seconds": null, "reason": null},
    {"task": "d:test", "state": "cached", "seconds": null, "reason": null}
  ]
}
```

With `--json`, a refusal or an error prints as JSON on standard output, as `{"error": "...", "fix": "..."}`, with `file` and `line` when it has them. The exit code is the same.

## urepo run

```text
$ urepo run --help
Run tasks, and skip what did not change.

Usage: urepo run [what...] [options] [-- arguments]

Arguments:
  what   A project's task, such as a:test
         A project, such as a or a:, for all of its check tasks
         A task, such as test or :test, in every project below this folder
         Nothing, for every check task below this folder

Options:
  --watch      Run again when a file changes
  --all        Run cached tasks too
  --dry-run    Show what would run, and why
  --json       Print the result as JSON
  -h, --help   Show help
```

Arguments after `--` go to the command of the task. With `--dry-run`, a task that would fail before it runs shows `would fail`, and urepo exits with 0. `--dry-run` installs no tool and writes no lock. See [Tasks](../guides/tasks.md).

## urepo list

```text
$ urepo list --help
Show projects and tasks.

Usage: urepo list [project] [options]

Arguments:
  project   A project, such as a, with each of its links and tasks
            A workspace, such as engine, with each of its projects
            Nothing, for one row for each project

Options:
  --json       Print the result as JSON
  -h, --help   Show help
```

See [Projects](../guides/projects.md).

## urepo up

```text
$ urepo up --help
Start local services.

Usage: urepo up [project] [options]

Arguments:
  project   A project, such as a, for its services and the services that it runs with
            Nothing, for the services of every project below this folder

Options:
  --json       Print the result as JSON
  -h, --help   Show help
```

See [Services](../guides/services.md).

## urepo down

```text
$ urepo down --help
Stop local services.

Usage: urepo down [options]

Options:
  --json       Print the result as JSON
  -h, --help   Show help
```

It stops the services of this worktree.

## urepo deploy

```text
$ urepo deploy --help
Deploy a project to an environment.

Usage: urepo deploy [what] [options]

Arguments:
  what   A project and an environment, such as a@qa
         all and an environment, such as all@qa, for each project that is behind
         Nothing, to show what each environment runs

Options:
  --commit <commit>   Deploy this commit, such as 8d2c7f0 to roll back
  --approve           Approve a deploy that waits for approval
  --force <reason>    Deploy a commit that the environment before never ran, and record why
  --dry-run           Show what a deploy would do, and which rule holds it
  --json              Print the result as JSON
  -h, --help          Show help
```

See [Environments](../guides/environments.md).

## urepo init

```text
$ urepo init --help
Set up urepo in a repository.

Usage: urepo init [options]

Options:
  --json       Print the result as JSON
  -h, --help   Show help
```

In a new repository, it writes `urepo.toml` and the workflows. Later, it writes the workflows again when `urepo.toml` changed in a way that they must follow. See [CI](../guides/ci.md).

## urepo install

```text
$ urepo install --help
Install the pinned tools.

Usage: urepo install [options]

Options:
  --json       Print the result as JSON
  -h, --help   Show help
```

See [Tools](../guides/tools.md).

## urepo check

```text
$ urepo check --help
Check the configuration.

Usage: urepo check [options]

Options:
  --json       Print the result as JSON
  -h, --help   Show help
```

It reads only the repository. It prints `ok` when the file, the lock, and the workflows agree:

```text
$ urepo check
ok
```

When they do not agree, it shows each problem and its fix:

```text
$ urepo check
urepo.toml:15: project.a.needs names e, which is not a project
  fix: remove "e" from project.a.needs, or write one of a, b, c, d
urepo.lock is behind urepo.toml: node 24.19.0 is not in it
  fix: urepo install
.github/workflows/deploy.yml is behind urepo.toml
  fix: urepo init
```
