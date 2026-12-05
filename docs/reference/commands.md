# Commands

urepo has eight commands. Each command does one job. This page shows the help of urepo, the exit codes, and the JSON. `urepo <command> --help` shows the help of one command.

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
  check     Check that the file, the lock, and the workflows agree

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
| `2` | The command line is wrong, a file breaks a rule, or the folder is not in a repository with `urepo.toml` |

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

With `--json`, an error prints on standard output as a list of problems, in the form of `urepo check --json`. Each problem has `file`, `line`, `problem`, and `fix`. The exit code is the same.

## The commands

| Command | What it does | Guide |
| --- | --- | --- |
| `urepo run` | Runs tasks, and skips what did not change | [Tasks](../guides/tasks.md) |
| `urepo list` | Shows the projects, and the links and tasks of one project | [Projects](../guides/projects.md) |
| `urepo up` | Starts the local services of a project, and follows their logs | [Services](../guides/services.md) |
| `urepo down` | Stops the local services of this worktree | [Services](../guides/services.md) |
| `urepo deploy` | Shows what each environment runs, or deploys a project to an environment | [Environments](../guides/environments.md) |
| `urepo init` | Writes `urepo.toml` and the workflows, and writes the workflows again when they must follow the file | [CI](../guides/ci.md) |
| `urepo install` | Installs the pinned tools | [Tools](../guides/tools.md) |
| `urepo check` | Prints `ok` when the file, the lock, and the workflows agree, or else each problem and its fix | [CI](../guides/ci.md) |
