# Services

A service is something that a project needs running on your machine, such as a database. `urepo up` starts the services of a project from its Compose file. Each git worktree gets its own containers, ports, and volumes.

## Name the services of a project

```toml
[project.a.services]
compose = "compose.yaml"
ports   = ["a", "db"]

[project.c.services]
with = ["a"]
```

| Key | Meaning |
| --- | --- |
| `compose` | The Compose file, in the folder of the project |
| `ports` | The names that get a port on your machine |
| `with` | The projects whose services this project runs with |

## Use the ports

urepo gives each name in `ports` a port on your machine. It passes the port to the Compose file and to every task as a variable, `UREPO_PORT_<PROJECT>_<NAME>`:

```yaml
# a/compose.yaml
services:
  a:
    build: .
    ports:
      - "${UREPO_PORT_A_A}:8000"
  db:
    image: postgres:18
    ports:
      - "${UREPO_PORT_A_DB}:5432"
```

A test task of `a` reads the same `UREPO_PORT_A_DB`, so it uses the database of its own worktree.

## Start and stop the services

`urepo up a` starts the services of `a`, and waits until they are ready. It shows the address of each service, and then follows their logs:

```text
$ urepo up a
a    http://localhost:20417   ready
db   localhost:20418          ready
```

`urepo up c` starts the services of `a` too, because `c` runs with them. `urepo up` with no project starts the services of every project below this folder.

`urepo down` stops the services of this worktree:

```text
$ urepo down
a    stopped
db   stopped
```

## Each worktree gets its own ports

urepo gives each worktree a block of ports. It keeps the block until the worktree is gone. So two worktrees, or two coding agents, run the same services at the same time:

```text
$ urepo up a
a    http://localhost:20417   ready
db   localhost:20418          ready

$ urepo up a
a    http://localhost:20437   ready
db   localhost:20438          ready
```

## Start the services for a task

`services = true` starts the services of the project before the task runs. In CI, urepo stops them after the task:

```toml
[project.a.task.test]
run      = "uv run --locked pytest"
services = true
```
