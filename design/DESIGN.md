# urepo design

## What urepo is

urepo turns a commit into tested and deployed projects, in a repository that holds many projects.

It does three things:

1. It knows which projects a commit changes.
2. It tests those projects, and skips the rest.
3. It deploys each of those projects by itself, through `dev`, `qa`, and `prod`.

urepo has a small core and extensions. The core knows six things: projects, tasks, builds, environments, services, and tools. An extension teaches it a language, a host, a forge, or a way to run local services. urepo ships with the extensions for Cargo, uv, npm, Railway, Cloudflare Workers, Pulumi, GitHub, and Docker Compose.

One small repository, `acme`, is the example in every section.

## An example, from a change to a deploy

The repository `acme` has three projects that are deployed, `a`, `b`, and `c`, and one package, `d`. `a` and `b` use `d`. `c` does not.

```text
acme/
├── urepo.toml
├── .gitignore
├── a/
│   ├── pyproject.toml
│   └── app.py
├── b/
│   ├── pyproject.toml
│   └── app.py
├── c/
│   ├── package.json
│   ├── wrangler.jsonc
│   └── index.html
└── d/
    ├── pyproject.toml
    └── prices.py
```

`a` and `b` are Python web apps, `c` is a website, and `d` is a Python package. `c/wrangler.jsonc` names the Worker of each environment, and `.gitignore` keeps the built files of `c` out of git. `a` says that it uses `d` in its own manifest:

```toml
# a/pyproject.toml
[project]
name         = "a"
dependencies = ["d"]

[tool.uv.sources]
d = { path = "../d" }
```

```python
# d/prices.py
def total(prices):
    return sum(prices)
```

### Add urepo

```text
$ urepo init
found 4 projects
  a   python   needs d   (a/pyproject.toml)
  b   python   needs d   (b/pyproject.toml)
  c   js
  d   python

wrote urepo.toml
wrote .github/workflows/check.yml
```

urepo finds the projects and the links between them by itself. It does that again on every run, so what it found is always up to date. The file holds only what you decide. `urepo init` writes `name`, `urepo`, and the tasks that a pull request must pass. You add the tools, the environments, and how each project is deployed:

```toml
# urepo.toml
name         = "acme"
urepo        = "202612.5.0"
environments = ["dev", "qa", "prod"]

[tools]
node   = "24.18.0"
python = "3.11.14"
uv     = "0.10.9"

[check]
tasks = ["build", "test", "lint"]

[project.a]
deploy = "railway"

[project.b]
deploy = "railway"

[project.c]
deploy = "wrangler"
```

Then `urepo init` writes the deploy workflow, and names the two rules that GitHub must hold:

```text
$ urepo init
updated .github/workflows/check.yml
wrote .github/workflows/deploy.yml

Only main deploys when GitHub holds two rules:
  dev, qa, and prod accept only main   Settings, Environments, Deployment branches
  main is protected                    Settings, Branches
```

The file does not list `d`, and it does not say that `a` needs `d`. urepo reads both from the manifests each time it runs. `urepo list` shows what it found:

```text
$ urepo list
project   lang     needs   deploys with   tasks
a         python   d       railway        test lint
b         python   d       railway        test lint
c         js               wrangler       build test lint dev
d         python                          test lint
```

Every environment runs commit `8d2c7f0` of each project when the example starts.

### 1. A small change to c

You edit `c/index.html`.

```text
$ urepo run test
c:test   ran      3s   index.html changed
a:test   cached
b:test   cached
d:test   cached
```

Only `c` runs. The pull request runs the same check, with one job, for `c`. You merge it as commit `3e1f0c2`. urepo builds `c` one time and deploys it to `dev`. It does not touch `a` or `b`.

```text
$ urepo deploy
project   dev       qa                   prod
a         8d2c7f0   8d2c7f0              8d2c7f0
b         8d2c7f0   8d2c7f0              8d2c7f0
c         3e1f0c2   8d2c7f0   1 behind   8d2c7f0   1 behind
```

### 2. Deploy c

```text
$ urepo deploy c@qa
c@qa goes from 8d2c7f0 to 3e1f0c2, which dev runs. Requested.
```

After the deploy job of `qa` runs, deploy `c` to `prod`:

```text
$ urepo deploy c@prod
c@prod goes from 8d2c7f0 to 3e1f0c2, which qa runs. Requested.
```

`qa` and `prod` get the build that `dev` runs. Nothing is built again.

### 3. A small change to a and to d

One commit adds a tax rate to `d/prices.py`, and uses it in `a/app.py`.

```text
$ urepo run test
d:test   ran      4s   prices.py changed
a:test   ran      9s   app.py changed
b:test   ran      8s   needs d
c:test   cached
```

`b` did not change, and its tests run. `b` needs `d`, so a change to `d` that breaks `b` fails here, before the merge.

You merge it as commit `7b9d4a5`. urepo builds `a` and `b`, because both hold `d`, and deploys both to `dev`.

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   8d2c7f0   1 behind   8d2c7f0   1 behind
b         7b9d4a5   8d2c7f0   1 behind   8d2c7f0   1 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

`d` has no row. It is a package, and it goes out inside `a` and `b`.

### 4. Deploy a

```text
$ urepo deploy a@qa
a@qa goes from 8d2c7f0 to 7b9d4a5, which dev runs. Requested.
```

After the deploy job of `qa` runs, deploy `a` to `prod`:

```text
$ urepo deploy a@prod
a@prod goes from 8d2c7f0 to 7b9d4a5, which qa runs. Requested.
```

After the deploy job of `prod` runs, every environment runs `a` at `7b9d4a5`:

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   7b9d4a5              7b9d4a5
b         7b9d4a5   8d2c7f0   1 behind   8d2c7f0   1 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

Nothing happens to `b` in `qa` or `prod`. It keeps its old build, with the old `d` inside. urepo shows that `b` is one commit behind, so the new `d` is not forgotten.

### 5. A small change to b

You edit `b/app.py`, and merge it as commit `a4c2e88`.

```text
$ urepo run test
b:test   ran      8s   app.py changed
a:test   cached
c:test   cached
d:test   cached
```

urepo builds `b` and deploys it to `dev`. `b` is now two commits behind in `qa`. One changed `d`, and one changed `b`. The next deploy of `b` carries both, and says so:

```text
$ urepo deploy b@qa
b@qa goes from 8d2c7f0 to a4c2e88, which dev runs. Requested.
  7b9d4a5   changes d
  a4c2e88   changes b
```

## The core and its extensions

urepo is to a repository what Kubernetes is to a cluster. You describe what the repository holds and where each project is deployed. urepo keeps it tested and deployed.

### Six primitives

The core knows six things. Each one has the same two halves: what you declare, and what urepo tracks. Every command makes the two match. So `urepo up`, `urepo install`, and `urepo deploy` do nothing when the two already match, and `urepo run` skips each task that is cached.

| Primitive | What it is | What you declare | What urepo tracks |
| --- | --- | --- | --- |
| Project | A folder that you test or deploy as one unit | Nothing, or a link that its manifest does not state | The links it found, and the source of each one |
| Task | A command of a project | Its command, when the language does not give it | `cached`, or the reason that it must run |
| Build | A project at one commit, made ready to run | Nothing. urepo makes it | That it exists, and where: an image, or the files of a site |
| Environment | A place where builds run, such as `dev`, `qa`, and `prod` | Its name, its place in the order, and who approves | Which build of each project it runs |
| Service | Something that a project needs running on your machine | A Compose file and its ports | Up or down, and on which ports |
| Tool | A program at an exact version | The program and the version | Locked, and installed or not |

A deploy is not a seventh thing. It is one sentence made from these: this environment should run this build. urepo holds that sentence until it is true.

- To promote is to point an environment at a build that exists.
- A rollback points an environment at an older build.
- What is live is one fact for each project and environment.

### Four kinds of extension

The core does not know what Rust is, what GitHub is, or what Docker is. Extensions tell it. Each extension works on one or two primitives, and no extension can add a new one.

| Extension point | Works on | What it tells the core | Ships with urepo |
| --- | --- | --- | --- |
| Language | Project, Task | Which folders are projects, what each one needs, and which tasks it has | `urepo-lang-rust-cargo`, `urepo-lang-python-uv`, `urepo-lang-js-npm` |
| Deploy | Build, Environment | How to make a build of a project, and how to make an environment run it | `urepo-deploy-railway`, `urepo-deploy-wrangler`, `urepo-deploy-pulumi` |
| Forge | Task, Environment | Where the checks run, and where the record of what each environment runs lives | `urepo-forge-github` |
| Services | Service | How to start and stop what a project needs on your machine | `urepo-services-compose` |

Every extension has the name `urepo-<point>-<name>`, and the name says what you write in `urepo.toml`. `urepo-deploy-railway` is `deploy = "railway"`. `urepo-lang-python-uv` is `lang = "python"`, for a project that uses uv.

Each one is its own package, and it reaches the core only through the questions of its extension point. The eight in this table are built into the urepo that you download, so there is nothing to install. [Write an extension](#write-an-extension) shows how to add one.

Two things are not extensions, because they are data and not knowledge:

- **A tool** is an address, a checksum, and the names of its programs. [Tools](#tools) says how to add one.
- **The shared cache** is a bucket that speaks the S3 protocol, which Amazon S3, Cloudflare R2, and others all do.

## The file

One file at the root of the repository, `urepo.toml`, holds what you decide. urepo finds the rest on every run. The example above shows a whole file.

| Part | What it says |
| --- | --- |
| `name`, `urepo` | The name of the repository, and the exact version of urepo that it uses |
| `environments` | Where projects are deployed, in order. The first one takes each merge. Each later one takes what the one before it runs |
| `[environment.<name>]` | `approve` lists who can approve a deploy to that environment. `auto = true` makes it take each build by itself. It is optional |
| `[tools]` | The exact versions of the programs that tasks use |
| `[check]` | `tasks` lists the tasks that a pull request must pass. `runner` sets the CI runner of every job |
| `passthrough`, `[env]` | The variables that every task gets: the named variables of your shell, and fixed values |
| `[cache]` | A bucket that shares task results with every laptop: `bucket` is its `s3://` address, and `endpoint` is the address of its S3 service. It is optional |
| `[tool.<name>]` | A program that urepo does not know: `url` is the address of its archive, and `programs` lists the names of its programs. `url` can hold `{version}` and `{target}` |
| `ignore` | Folders where urepo does not look for projects |
| `[project.<name>]` | What you decide for one project |
| `[lang.<name>]` | A language that urepo does not ship, or the tasks of one that it ships |
| `[deploy.<name>]` | A way to deploy that urepo does not ship |

urepo finds each project by itself, so a project needs a table only when you decide something about it:

| Key | Meaning |
| --- | --- |
| `folder` | The folder of the project, when the name of the folder is not the name of the project |
| `deploy` | How it is deployed: `railway`, `wrangler`, `pulumi`, or your own commands. A project without it is not deployed |
| `needs` | A link that no manifest states, such as a Python package that needs a Rust crate |
| `without` | A link that urepo found and that you do not want |
| `lang` | Its language, when urepo cannot tell, or when two fit |
| `task`, `services`, `tools` | Tasks, local services, and tool versions that only this project has |

urepo finds these on every run, and never writes them down:

- **The projects.** A folder is a project when a language extension recognises it, for example by a `pyproject.toml`. A project has the name of its folder, such as `a`, or the name of the `[project.<name>]` table whose `folder` names it. The root of the repository is a project only when a language finds a manifest with tasks there, and its name is `name` of `urepo.toml`. A folder project with that name is an error of every command. When two project folders have one name, each project takes the shortest end of its path that is unique, such as `service/web`. urepo never uses the name in a manifest, and `urepo list` shows each name. A `[project.<name>]` table that names no project is an error that lists the close names.
- **The links.** The source of a link is a manifest, such as the path dependency in `a/pyproject.toml`. The language says if a link is for the build or only for tests. The order of tasks follows build links. Each link makes the files of the other project part of what the project reads. A cycle of links is an error only when each link of it is a build link.
- **The tasks.** Each language gives its projects their tasks.

Nothing is hidden. `urepo list a` shows each link and each task of `a`, with its source: a file or an extension. What you write in the file always wins over what urepo finds.

### Names

A name that urepo prints is a name that you can type back as an argument. `a` is a project, `a:test` is a task, and `a@qa` is a deploy.

- A project, task, tool, language, or deploy extension name holds letters, digits, `.`, `_`, and `-`. It does not start with `-`, and it is not `all`, `.`, or `..`.
- A project name also holds `/` in the end of a path that makes it unique.
- An environment name holds letters, digits, `_`, and `-`, and does not start with `-`.
- A folder or a name that breaks this rule is an error with its fix.

### Change the tasks of a language

Every Python project has a `test` task that runs `uv run --locked pytest`. One table changes that for the whole repository:

```toml
[lang.python.task]
test = "uv run --locked pytest -q"
```

A project can change it for itself, in `[project.a.task]`. urepo reads only the `urepo.toml` at the root of the repository. A `urepo.toml` below the root is an error of every command. Its fix moves what it holds into the root file.

## Projects and tasks

### Projects

A project is a folder that you test or deploy as one unit.

- urepo finds the projects and their links on every run. It keeps what it read until a manifest changes, so the second run is fast.
- When `d` changes, the tasks of `a` and `b` run again, because both need `d`.
- **A lockfile change does not touch everything.** The language extension tells urepo which locked packages each project uses. urepo runs only the projects that use the changed one. When the extension cannot tell, the change touches every project of that lockfile.
- **One bad manifest does not stop the repository.** A manifest that urepo cannot read fails its own project. Each project that needs it is `skipped`, and every other project runs. urepo never shows `cached` for a task that it could not check.
- A workspace is a group of projects that share one lockfile at its root, such as a Cargo workspace. Each member of a workspace is a project: a crate, a uv package, or an npm package. So a change to one crate tests that crate and the crates that need it, and not the whole workspace. `urepo list` folds the members that are not deployed into one row for their workspace, such as `engine (20 crates)`, and `urepo list engine` shows them.
- **One process for a workspace.** A language extension can run one task for several projects of a workspace with one command, such as `cargo test -p a -p b`. urepo then starts one process for the projects of that workspace that have work. It still shows one row for each project, with its own state.

### Tasks

A task is a command of a project. A project gets its tasks from its language. A Rust project gets `build`, `test`, `lint`, and `format`. A Python project gets `test` when pytest is in its lock, and `lint` and `format` when ruff is. A JavaScript project gets each script of its `package.json`. A project can add, replace, or remove its tasks:

```toml
[project.a.task]
migrate = "uv run alembic upgrade head"
format  = false

[project.a.task.test]
run    = "uv run --locked pytest"
shards = 2
```

`format = false` removes a task that the language gives. A task is a command, or a table with these keys:

| Key | Meaning |
| --- | --- |
| `run` | The command, or a list of commands |
| `after` | Tasks that finish first: `build` in the same project, `^build` in each project that it needs, or `d:build` |
| `inputs` | Files to add, or to leave out with a leading `!`. Each entry is a path or a pattern with `*` and `**`, from the folder of the project, or from the root of the repository with a leading `/`. A folder means each file below it. By default a task reads the files of its project and of the projects that it needs |
| `outputs` | The files that the task writes. urepo keeps them and restores them |
| `env`, `secrets` | Variables of your shell that the task gets |
| `services` | `true` starts the local services of the project before the task, and stops them after it in CI |
| `shards` | Split the task over this many CI jobs |
| `retries` | Run the task again when it fails, this many times. The summary marks a task that passed on a retry |
| `runner` | The CI runner of the task |

An output is a path inside the folder of its project, such as `dist`. It is not the folder itself, it holds no folder of another project, and it lies in no folder of another project. It lies in no `.git` folder, no submodule, and no other git repository. It holds no file that urepo or a language reads, such as `urepo.toml` or a lockfile. A path that breaks this rule is an error of every command.

A file in an output is urepo's only when a run of the task made or changed it, or when urepo restored it. urepo never changes and never removes any other file. It restores a result only when each file in the outputs is urepo's and has the content that urepo gave it. When one file is not, urepo runs the task, and the reason names that file.

An output that holds a file that git tracks fails the task before it runs. So does an output with a symbolic link on its way. The error names the fix. urepo compares an output with tracked files, project folders, and other outputs with no regard to case or Unicode form. So `Src` is `src`, and `café` is one name, on every disk. A task of the same project reads the outputs of a task only when it names that task in `after`.

In a JavaScript project, every script in `package.json` is also a task. `urepo run c:dev` runs the `dev` script of `c`. A script named `test:unit` is the task `test.unit`. A folder whose `package.json` has `workspaces`, or that has `pnpm-workspace.yaml`, is the root of a workspace and not a project.

The core adds no `after`. The `build` task that a language gives has `after = ["^build"]`, and its `test` task has `after = ["^test"]`. So a failed `d:test` leaves `a:test` `skipped`. `^build` reaches through a project that has no `build` to the projects that it needs. `urepo list a` shows the `after` of each task, with its source. Every other task, such as `dev`, `lint`, or a task of the file, waits for nothing unless it says so.

Each language knows the command that installs the dependencies of a workspace, such as `npm ci` or `uv sync --frozen`. Before the first task of a project runs, urepo installs the dependencies of its workspace. It does that again only when a manifest or the lockfile changes, or when a folder that the install makes, such as `node_modules`, is gone. The install is not a task, and `urepo run` shows it only when it fails. Setup that only one project needs, such as a browser for its end to end tests, is an ordinary task that its `test` waits for.

### When a task runs again

urepo runs a task again only when one of these changed. The reason shows beside the task.

| What changed | The reason that `run` shows |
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
| The operating system or the processor | `linux-x86_64 is new` |
| Nothing, but you asked for `--all` | `--all` |
| Nothing, but it never ran | `first run` |
| Nothing, but its result is no longer in the cache | `no cached result` |
| Nothing, but an older urepo made the result | `urepo is new` |
| Nothing, but an output holds a file that urepo did not put there | `dist/notes.txt is not from this task` |
| Nothing, and urepo does not cache it | `runs each time` |

What a task reads is everything that can change its result:

- Its command, and the part of `urepo.toml` that defines the task.
- The files of its project and of each project that it needs, with their content and their executable bit. A new, a removed, or a renamed file counts. A symbolic link counts as its target, and urepo never follows it. A submodule counts as its files. A file that git ignores counts only when `inputs` names it.
- The results of the tasks that it waits for. So a change that runs `c:build` again also runs `c:test` again.
- Every file at the top of the root folder of its workspace. A folder at the root that is not a project is read by no task, unless `inputs` names it. `urepo list a` shows what each task of `a` reads from outside `a`. The lockfile counts through the locked packages that its project uses, when the language can tell them, or else whole.
- The versions of the pinned tools that it reads: the tools that its language names for it, such as `python` and `uv`, or every tool of its project when the file gives its command.
- The variables of `[env]` and `env`, the operating system, and the processor.

A task also gets `HOME`, `TMPDIR`, `LANG`, and `TERM` of the machine, and on Windows `USERPROFILE`, `TEMP`, and `TMP`. These and the variables of the ports of services are not part of what it reads. No path of a machine is part of it. So a result made in CI shows `cached` on a laptop with the same files, tools, and platform.

urepo reads what a task reads when the task is about to start. When an input changes while the task runs, urepo does not keep the result. When urepo cannot tell what a task reads, it runs the task.

### Check tasks and other tasks

The tasks in `[check]` are the ones that a pull request must pass. urepo runs them in CI. `urepo run` with no task runs all of them, so one word on your machine does what the check will do. Every other task, such as `dev` or `migrate`, runs in CI only when a check task waits for it.

What urepo caches does not depend on `[check]` alone. urepo caches a task when it is a check task, when a check task waits for it, or when it has `outputs`. Every other task runs each time you ask for it. A task with `secrets` is cached on your machine only, so CI runs it each time. A task that is not a check task and has no `outputs`, but that a check task waits for, is cached on your machine only too. Its effect stays on the machine, such as a browser that it installs, so a new CI runner runs it again. A task that failed is never cached.

### Variables

A task starts with an empty environment, so it gives the same result on every machine. It gets only what the file names:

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

### The cache

urepo keeps each result on your machine, in `~/.urepo/cache`.

- **CI keeps results between runs with no setup.** Each job restores the task results of the last run of `main` and of its own branch from the cache of the forge. Only a run on `main` saves them. So the second check of a new repository is already fast.
- **A bucket shares them with laptops too.** With a bucket in `[cache]`, the check of a push to `main` writes its results there. Its key is a secret of the GitHub environment `main`, which accepts only `main`. A pull request reads the results of the last check of `main` from the cache of the forge, and never gets the key. A laptop reads the bucket with the key of its person.
- **Only `main` writes.** A pull request can read the shared cache and can never write to it, so it cannot put a false result there.
- **urepo downloads only what is needed from a bucket.** A cached task whose files nothing uses costs no download.
- **The cache trims itself.** A result that no run uses for 14 days leaves the cache.
- **A restore keeps the permission bits of each file.** So a script in an output stays executable.
- **urepo reads the credentials of the bucket from your variables.** These are `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, and `AWS_SESSION_TOKEN`.
- A cache that does not answer never fails a run.

## Commands

urepo has eight commands. Each one does one job, and no two do the same job.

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

A command exits with 0 when it did what you asked. It exits with 1 when urepo refuses it, when a task or a deploy fails, or when `urepo check` finds a problem. It exits with 2 when the command line is wrong, when a file breaks a rule, or when the folder is not in a repository with `urepo.toml`.

| You want to | You type |
| --- | --- |
| Run something that the project defines, such as its tests | `urepo run test` |
| Start what stays in the background, such as its database | `urepo up` |
| Run any other program | Its name. The pinned tools are already on your `PATH` |

The help of one command has the same shape:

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

### How every command reads

The same few rules hold for the help, the output, and the errors of every command:

- **One flat list.** The help has no groups. The order does the grouping: what you use each day comes first, and setup comes last.
- **Names on the left, one line each.** Every line starts with a verb and says what the command does. The arguments are in the help of that command.
- **The same shape one level down.** The help of a command has a sentence, a usage line, its arguments, and its options, in that order.
- **One row for each thing.** A table shows one project, one task, or one environment in each row, and no row repeats the row above it.
- **Three spaces between columns.** Every table of every output puts three spaces between two columns.
- **A name that urepo prints is a name that you can type.** `a:test` in a failed run is what you give to `urepo run`. `c@qa` in the sentence of a deploy is what you give to `urepo deploy`. [Names](#names) has the rule.
- **An error names the fix.** It says what is wrong, where, and the command or the line that corrects it. With `--json`, an error prints as a list of problems, each with `file`, `line`, `problem`, and `fix`, as `urepo check --json` prints them.
- **No inside words.** The output speaks of projects, tasks, builds, environments, services, and tools. It never speaks of how the cache works: hashes, blobs, digests, cache keys, stores, or stale results. `key` is a word of the file, for a key of `urepo.toml`.

### `urepo list`

```text
$ urepo list
project   lang     needs   deploys with   tasks
a         python   d       railway        test lint
b         python   d       railway        test lint
c         js               wrangler       build test lint dev
d         python                          test lint
```

One row for each project. With a project, it shows each link and each task, with the source of each:

```text
$ urepo list a
a   python   deploys with railway

needs   from
d       a/pyproject.toml

task   runs                           after   from     state
test   uv run --locked pytest         ^test   python   cached
lint   uv run --locked ruff check .           python   cached
```

### `urepo run`

```text
$ urepo run a:test             # the test task of project a
$ urepo run a                  # every check task of project a
$ urepo run test               # the test task of every project below this folder
$ urepo run                    # every check task, as the pull request will run them
$ urepo run a:test b:test      # two at a time
$ urepo run a:test -- -k tax   # arguments for the command of the task
$ urepo run a:test --watch     # run again each time a file changes
```

A task belongs to a project, so its name is `project:task`. That is also how every command prints it, so you can copy a name from the output and run it.

A single word can be a project or a task. When a repository has both a project and a task with that name, urepo does not guess. It stops, and its fix gives both full names:

```text
$ urepo run docs
docs is a project and a task
  fix: urepo run docs: for every check task of the project docs, or urepo run :docs for the task docs in every project
```

The colon says which side a word is on. A word before it is a project, and a word after it is a task.

`--dry-run` shows what would run, and why:

```text
$ urepo run test --dry-run
d:test   would run   prices.py changed
a:test   would run   needs d
b:test   would run   needs d
c:test   cached
```

A task that would fail before it runs shows `would fail`, with the error under the table, and `--dry-run` exits with 0. `--dry-run` changes nothing: it installs no tool and writes no lock.

urepo keeps the log of each task in `~/.urepo/logs/<checkout>/<task>.log`. Two runs in one checkout run each task one time: a run waits while the other runs that task.

When a task fails, urepo shows the end of its output, and skips the tasks that wait for it:

```text
$ urepo run test
d:test   failed    4s   prices.py changed
a:test   skipped        d:test failed
b:test   skipped        d:test failed
c:test   cached

d:test failed:
  FAILED tests/test_prices.py::test_total - assert 3 == 4
```

### `urepo up` and `urepo down`

```text
$ urepo up a
a    http://localhost:20417   ready
db   localhost:20418          ready
```

`up` starts the services of the project, waits until they are ready, and follows their logs. A port whose name is the name of its project shows as `http://localhost:<port>`, and every other port as `localhost:<port>`. `urepo up --json` prints the services and follows no logs. `down` stops the services of this worktree.

### `urepo deploy`

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   7b9d4a5              7b9d4a5
b         a4c2e88   8d2c7f0   2 behind   8d2c7f0   2 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

Without a project, it shows what each environment runs. An environment that runs no build of a project shows `none`. When the newest deploy to an environment failed, its cell shows `failed` in place of how far it is behind. With a project, such as `urepo deploy b@qa`, it deploys. The Deploys section has the rules.

### `urepo init`

In a new repository, it writes `urepo.toml` with `name`, `urepo`, and `[check]`, and the workflows. Later, it writes the workflows again when `urepo.toml` or the workspaces of the projects change in a way that they must follow:

```text
$ urepo init
updated .github/workflows/deploy.yml
```

### `urepo install`

```text
$ urepo install
node     24.18.0   installed
python   3.11.14   ready
uv       0.10.9    ready
```

`ready` means that the tool was already on this machine. A task, or a program that you type, installs a tool the first time it needs it. `install` fetches them all ahead of time, for a new laptop or a CI image. Outside a repository, `install` only makes the entries of `~/.urepo/bin`.

### `urepo check`

```text
$ urepo check
.github/workflows/deploy.yml is behind urepo.toml
  fix: urepo init
```

It reads only the repository. It prints `ok` when the file, the lock, and the workflows agree with each other.

## Tools

`[tools]` pins the exact version of each program that tasks use. Every laptop and every CI runner then uses the same Node, Python, and uv.

- **The lock.** `urepo.lock` holds the address and the checksum of each tool for each platform. urepo writes it when a pin changes on your machine. The lock is behind only when it does not hold a pinned tool at its pinned version. CI refuses a lock that is behind.
- **Tasks see the pinned tools, and not the other programs of your machine.** A task gets the folders of its pinned tools on its `PATH` directly. A task that calls `python` gets the pinned Python, on every machine.
- **Your shell sees them too, with no setup.** The installer puts one folder, `~/.urepo/bin`, on your `PATH`, on a laptop and on a CI runner. It holds `urepo`, and one entry for each program of each known tool, such as `node`, `npm`, and `npx`. Inside a repository, a name runs the pinned version. In the folder of a project that pins its own version, it runs that version. Outside a repository, or for a tool that the repository does not pin, it runs the next program of that name on `PATH`. You type `python script.py`, and there is no urepo command for it.
- **A tool that a repository adds is for its tasks.** A tool of a `[tool.<name>]` table is on the `PATH` of the tasks of that repository only. When the table replaces where urepo gets a known tool, the entry of that name runs the next program on `PATH` in that repository.
- **A pinned tool installs on first use.** It installs from the lock. When the lock does not have the pin, the name fails and tells you to run `urepo install`. A name that you type never changes the lock.
- **One project can differ.** `[project.a.tools]` with `python = "3.13.2"` gives `a` a different version.

The folder has two known limits:

- `sudo`, cron, and other places that do not read your shell profile do not see the folder.
- On Windows, a machine-wide install of the same tool comes first on `PATH`.

urepo knows where to get `python`, `node`, `uv`, `pnpm`, `bun`, `pulumi`, `railway`, and `cargo-nextest`. A `[tool.<name>]` table adds any other program, with `url`, the address of its archive, and `programs`, the names of its programs. `url` can hold `{version}` and `{target}`, which urepo replaces with the pinned version and the platform. A `[tool.<name>]` table with the name of a known tool replaces where urepo gets that tool. The lock holds its checksum. Rust stays with rustup and `rust-toolchain.toml`.

The `urepo` key pins urepo itself. An installed urepo of a different version downloads the pinned one and runs it.

## Local services

A project that needs a database or a queue on your machine names a Compose file:

```toml
[project.a.services]
compose = "compose.yaml"
ports   = ["a", "db"]

[project.c.services]
with = ["a"]
```

- `urepo up a` starts the services of `a`, and waits until they are ready.
- `urepo up c` starts the services of `a` too, because `c` runs with them.
- **Each git worktree gets its own containers, ports, and volumes.** Two worktrees, or two coding agents, can run the same services at the same time.
- **Ports never collide.** urepo claims a block of ports for a worktree, and keeps the claim until the worktree is gone.
- **A task can ask for them.** A task with `services = true` starts the services of its project before it runs.
- urepo gives each name in `ports` a host port, and passes it to the Compose file and to every task as a variable: `UREPO_PORT_`, the project, `_`, and the name, in upper case, with `_` for each other character:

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

A test task of `a` reads the same `UREPO_PORT_A_DB`, so it reaches the database of its own worktree.

## Checks

The forge runs the checks. With `urepo-forge-github`, urepo writes one workflow, `.github/workflows/check.yml`. It runs on each pull request and on each push to `main`, and it has no path filters.

1. **Plan.** urepo finds which check tasks have something to run for this commit.
2. **Run.** Each job runs its tasks and skips what is cached.
   - **Jobs.** One job starts for each project that has work. The projects of one workspace share a job, so their dependencies install and compile one time.
   - **Caches.** A job starts with the download caches of each language and with Rust's `target` from the last run. It does not keep `node_modules` or `.venv`.
   - **Shards.** A task with `shards` gets one job for each shard. urepo gives each job its part in `UREPO_SHARD`, such as `1/2`.
   - **The command of each shard.** The language gives it: `--splits` and `--group` of `pytest-split`, `--shard` of vitest, jest, and Playwright, and the partition of `cargo-nextest`.
   - **What each language needs.** Rust needs `cargo-nextest` pinned in `[tools]`, and Python needs `pytest-split` in the project. A test task that cannot split fails with an error that names the fix. It never runs all of its tests in one shard.
3. **Result.** One job named `result` passes only when every job passed. It fails when a task failed, and also when a job was cancelled or did not start. It is the only required check of the branch.

The summary of a run shows the same table as `urepo run`, with the reason for each task. This is the check of the commit that changes `a` and `d`, with the tests of `a` in two shards:

```text
d:test       ran      4s   prices.py changed
a:test 1/2   ran      5s   app.py changed
a:test 2/2   ran      4s   app.py changed
b:test       ran      8s   needs d
c:test       cached
```

- **A mark for each project.** After the check of a push to `main`, urepo writes one mark that says, for each project, passed or failed at that commit. Only a run on `main` can write it, and a deploy reads it. The summary of the run shows the table of the check for people. On GitHub a mark lasts 90 days. For an older commit, run its check again.
- **Runners.** The default runner is `ubuntu-latest`. `runner` in `[check]` sets the runner of every job. `runner` on a task sets it for that task.
- **Flaky tests.** A task with `retries` runs again when it fails. The summary marks a task that passed only on a retry, so the flake stays visible.
- **Dependencies.** A job installs nothing by itself. urepo installs the dependencies of each workspace before its first task, and before the deploy of one of its projects, as on your machine.
- **The same on your machine.** `urepo run --dry-run` shows what the check of your branch will run.

You do not edit the workflow. `urepo init` writes it again when `urepo.toml` or the workspaces of the projects change, and `urepo check` fails when the two disagree.

## Deploys

A deploy is one sentence: this environment should run this build of this project. urepo holds it until it is true. Each project is deployed by itself.

A commit that changes `c` and not `a` checks, builds, and deploys only `c`.

### Say how a project is deployed

A project names the deploy extension that it uses:

```toml
[project.c]
deploy = "wrangler"
```

A deploy extension knows two things: how to make a build of a project, and how to make an environment run it.

urepo puts `{environment}`, `{commit}`, and `{from}` in each deploy command. `{from}` is the commit that the environment ran before. urepo also puts `{context}`. That is a folder with the project, the projects that it needs, and the root files of their workspace, such as the lockfile. It also holds the manifest of each other member of that workspace. So a build with the locked versions works. Each folder keeps its path from the root of the repository. An image of `a` is built from `a` and `d`, and it is not rebuilt when `c` changes.

Three deploy extensions ship with urepo:

| Deploy extension | Build, once per commit | Run, once per environment |
| --- | --- | --- |
| `wrangler` | Runs the `build` task, and keeps the folder that `assets.directory` of the wrangler config names | Runs `wrangler deploy --env <environment>` with the wrangler config and the files of the build, and does not build again |
| `railway` | Builds one image from `{context}`, and notes which image it is | Sets the Railway service to the image, starts the deploy, and waits until Railway reports it healthy |
| `pulumi` | Runs the `build` task when the project has one, and keeps its files | Runs `pulumi up` on the stack of that environment, in the project as it was at the commit of the build |

The `run` of each of the three waits until the host reports the deploy as healthy. `verify` is an extra check of your own. A private image needs credentials on the host to pull it, and these are secrets of the environment in the forge.

A project can also give its own commands:

```toml
[project.a.deploy]
build  = ["docker build -f {context}/a/Dockerfile -t ghcr.io/acme/a:{commit} {context}", "docker push ghcr.io/acme/a:{commit}"]
run    = "sh tools/deploy.sh a {environment} {commit}"
verify = "sh tools/smoke.sh a {environment}"
```

| Key | Runs | Meaning |
| --- | --- | --- |
| `use` |  | The deploy extension whose keys the table sets, such as `railway` |
| `build` | Once per commit | Makes what will run: an image in a registry, or the files of a site |
| `keep` |  | Files that `build` makes and `run` needs. urepo keeps them with the build and restores them for `run` |
| `run` | Once per environment | Puts the build in one environment |
| `verify` | After each `run` | Checks that the environment works, for example with a smoke test. When it fails, the deploy fails |
| `secrets` |  | Secrets of the forge that the deploy commands get, with the meaning of `secrets` of a task |
| `after` |  | Projects whose deploy to an environment ends before this deploy to that environment starts, such as `after = ["infra"]`. It makes no link: nothing is read, and nothing runs again |

A deploy gets the secrets that its extension names, and the secrets that `secrets` of its table names, also with `use`. It never gets the token of the forge.

A build can also be a list of steps, each on its own runner, for an app that builds on several platforms.

Four facts hold for every deploy extension:

- **A build knows nothing of an environment.** That is why one build can run in `dev`, `qa`, and `prod`. The settings of an environment go in at `run`. When a `build` command names `{environment}`, urepo makes one build for each environment, and `urepo list` says so.
- **A build is known by its content.** urepo notes the content of an image, or of the kept files. A build that keeps no files and pushes no image is known by its `{context}`. A tag that moves cannot change what an environment gets.
- **A deploy uses the project at the commit of the build.** It uses the kept files of the build. `run`, `verify`, and the preview of `--dry-run` never read a newer commit.
- **A build lives where it can be found again.** An image lives in its registry. Kept files live in the cache of the machine that made the build, and in the bucket of `[cache]` when the file has one. Do not put an expiry rule on that bucket. Without a bucket, a deploy on another machine makes the build again from its commit. urepo keeps the build that each environment runs, and the build before it.
- **A deploy extension finds its target by name.** The secrets of an environment in the forge say which Railway environment it is, because a Railway token belongs to one environment. In it, `railway` uses the service with the name of the project. `wrangler` runs `wrangler deploy --env <environment>`, and the wrangler config of the project names the Worker of each environment. `pulumi` uses the stack with the name of the environment. The file names no ids. When the name of the service differs, the project says so:

```toml
[project.a.deploy]
use     = "railway"
service = "acme-api"
```

An image of a build goes to the registry that the forge gives, which is `ghcr.io/<owner>/<repository>/<project>` on GitHub, and is built from `<folder of the project>/Dockerfile`. `image` and `dockerfile` in `[project.<name>.deploy]` are keys of `railway`, as `service` is, and override the two. `dockerfile` is a path from the folder of the project. `railway` reads the secret `RAILWAY_TOKEN`, and `RAILWAY_REGISTRY_TOKEN` for a private image.

`wrangler` can take the `wrangler` program from the installed dependencies of the project. A site that differs in each environment names `{environment}` in `build` of `[project.<name>.deploy]`.

`pulumi` is different in one way. Each environment runs `pulumi up` at the commit, in the project as it was at that commit. The two rules still hold. But a deploy of an older commit runs the old program against the infrastructure of today, and Pulumi decides what that changes.

### Deploy

- **The first environment is automatic.** `dev` takes the newest commit of `main` when two things are true. Its check passed. A commit since the one that `dev` runs changes `a`, or a project that `a` needs. The deploy that follows each check of `main` builds that commit. While the check of the newest commit has not passed, `dev` keeps what it runs.
- **Each later environment takes a request.** `urepo deploy a@qa` deploys the build that `dev` runs. `urepo deploy a@prod` deploys the build that `qa` runs.
- **A later environment can be automatic too.** `auto = true` in `[environment.qa]` sends each build to `qa` as soon as `dev` runs it and its `verify` passed. The Deploy workflow has one job for each environment, in order. Each job runs in the forge environment of the same name. So it gets only the secrets of that environment. The job of `qa` runs after the job of `dev`, in the same run, and deploys what that job made live.
- **The same request works from the forge.** On GitHub, the Deploy workflow has a form with two fields, Project and Environment. `--commit`, `--approve`, and `--force` exist only on the command line.
- **`urepo deploy all@qa`** deploys every project that is behind in `qa`, with one request. When several projects go to one environment, after a merge or with `all@qa`, they go in waves, and a project goes after the projects that it needs. When one fails, the projects that need it wait, and the others continue. urepo shows what it did, then exits with the failure.
- **One build.** The check and the deploy share the result of the `build` task. On one machine, the build is made one time, and urepo restores its outputs.
- **An approval.** `approve = ["mara"]` in `[environment.prod]` names the people who can approve a deploy to `prod`. A request from one of them needs nothing more. A request from someone else is recorded and waits. `urepo deploy` shows it as `waiting for approval`, and `urepo deploy a@prod --approve` by a named person runs it.
- **Only `main` deploys.** The Deploy workflow runs only from `main`, and reads `urepo.toml` from `main`. So a branch cannot deploy itself, and cannot change who approves. This holds only when the forge refuses other branches. On GitHub, each environment must accept only `main`, and `main` must be protected. `urepo init` says how to set both. `urepo deploy` refuses to request a deploy to an environment that accepts other branches.

### The rules

The core deploys a commit to an environment only when both of these are true:

1. The checks of that commit passed, for the project and for each project that it needs.
2. The environment before runs that commit, or ran it at some time.

- `--force "the reason"` skips the second rule, for a hotfix. urepo records who did it, and the reason.
- A build whose `verify` failed in an environment does not count as running there. The next environment refuses it.
- Deploys to one environment take turns in one queue of the forge. urepo never cancels a deploy halfway, because it can hold a database migration. A deploy that hangs ends as `failed` at the time limit of its job, and blocks nothing after it.
- When `run` fails, urepo does not claim to know what the environment runs, because a command can stop halfway. `urepo deploy` shows `failed` beside the last commit that was live, and a new request tries again.
- A rollback is a deploy of an older commit: `urepo deploy a@prod --commit 8d2c7f0`. urepo keeps the build before the one that runs, so only `run` happens. A build that is older than that is made again from its commit.
- `--dry-run` shows what a deploy would do, and which rule holds it.
- When the environment already runs the build, `urepo deploy c@qa` prints `c@qa already runs 3e1f0c2, which dev runs.` and does nothing.

### What is live

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   7b9d4a5              7b9d4a5
b         a4c2e88   8d2c7f0   2 behind   8d2c7f0   2 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

A deploy needs the whole history of `main`. In a shallow clone, `urepo deploy` refuses, and its fix fetches the history.

`behind` counts the commits on `main` that change the project, or a project that it needs, since the commit that the environment runs. A commit that changes only `urepo.toml` changes a project only when what the file says about that project changes. That is its table, the tasks of its language, `[check]`, `[env]`, `passthrough`, and `ignore`. It is also the pin and the `[tool.<name>]` table of each tool that it reads, and the environments when it is deployed.

### Where the record lives

The forge holds it. With `urepo-forge-github`, each deploy is a GitHub deployment, and each request is a run of the Deploy workflow, so there is no server to operate. A deploy trusts only what a run of the workflows of urepo left, on a commit that `main` pointed at: the marks, and which build each environment runs. A GitHub deployment is for people. When the forge no longer holds a record that a deploy needs, urepo refuses. The fix says to run the check again, or to deploy to the environment before again. A request that waits for approval is a queued deployment, and urepo does not use the required reviewers of GitHub. The secrets of each environment live in the GitHub environment of the same name, with a key of the bucket: one that writes builds for the first environment, and one that reads them for the others. They reach only the deploy commands of that environment, and never a task. On your machine, `urepo deploy` uses the login of `gh`.

## Write an extension

The core decides what runs and what is deployed. An extension does the part that depends on a language, a host, or a forge. Most extensions are a few lines in `urepo.toml`. One that must compute something is a small program.

### In the file

A language that urepo does not ship:

```toml
[lang.go]
detect = "go.mod"

[lang.go.task]
build = "go build ./..."
test  = "go test ./..."
lint  = "go vet ./..."
```

Every folder with a `go.mod` is then a Go project, with three tasks.

A way to deploy to a host that urepo does not ship:

```toml
[deploy.fly]
build = ["docker build -f {context}/{project}/Dockerfile -t registry.fly.io/{project}:{commit} {context}", "docker push registry.fly.io/{project}:{commit}"]
run   = "fly deploy --app {project}-{environment} --image registry.fly.io/{project}:{commit}"
```

A project then says `deploy = "fly"`.

### As a program

A program is for a language or a deploy that must read or compute, such as a language extension that reads `needs` from a manifest. urepo starts the program, writes one question to it as JSON, and reads one answer.

```toml
[tools]
urepo-lang-go = "1.4.0"
```

urepo finds the program by its name, `urepo-lang-go`, as a pinned tool. The word after `urepo-lang-` is the language, so `urepo-lang-go-mod` is `lang = "go"`. An extension that two sources give is an error. A `[lang.<name>]` table without `detect` changes a language that an extension gives. A language program sees only `PATH` and `HOME`, and answers within five minutes. A deploy program gets only the variables that its extension and its table name, and answers within sixty minutes. This is one question that the core asks a language extension, and its answer:

```json
{"ask": "find", "root": "/work/acme", "folders": [".", "a", "b", "c", "d"], "version": 1}
```

```json
{
  "version": 1,
  "workspaces": [{"path": ".", "files": ["pyproject.toml", "uv.lock"], "lockfile": "uv.lock", "stub": ["pyproject.toml"], "keep": ["~/.cache/uv"], "install": "uv sync --frozen", "made": [".venv"]}],
  "projects": [{"path": "a", "workspace": ".", "needs": [{"path": "d", "from": "a/pyproject.toml"}], "locked": "9f2c41"}],
  "read": ["pyproject.toml", "uv.lock", "a/pyproject.toml"]
}
```

`folders` lists the folders where the extension can look. Each question and each answer has a `version`. `workspace` names the workspace of the project. `files` are the root files of the workspace, which `{context}` holds and each task of a member reads. `lockfile` names the one of them that locks the packages. `stub` lists the files that `{context}` holds of each other member of the workspace. `keep` lists the folders that a CI job keeps between runs. `install` is the command that installs the dependencies of the workspace. `made` lists the folders that `install` makes, such as `.venv`. `needs` gives the folder of each project that the project needs, and the manifest that says so. `locked` stands for the locked packages that the project uses. `read` lists the files that the answer read. urepo asks again only when one of them changes.

The answer to `tasks` gives each task with its command, its `after`, its `outputs`, its source, and its tools, such as `{"name": "test", "run": ["uv run --locked pytest"], "after": ["^test"], "outputs": [], "from": "python", "tools": ["python", "uv"]}`. `tools` names the tools that the task reads.

| Extension point | The questions that the core asks |
| --- | --- |
| Language | `find`: which folders are projects, and what does each one need? `tasks`: which tasks does this project have? |
| Deploy | `build`: make a build of this project at this commit, and say which build it is and where it lives. `run`: make this environment run this build. `verify`: check that the environment works. Each one gets `{context}` |
| Forge | `checks`: write what runs the checks and keeps task results between runs. `marks`: read which projects passed the check of a commit. `record`: save and read which build each environment runs. `request`: ask for a deploy |
| Services | `up`, `down`, and `status` |

The extensions that ship with urepo answer the same questions. They are built into urepo, so they need no program of their own. A program can answer for Language and for Deploy. The Forge and Services extensions are built in only, because their work does not fit one question and one answer.

Three rules keep extensions fast and safe:

- **One question for the whole repository.** urepo asks `find` one time per run, and not one time per project. It keeps the answer until a file that the extension read changes.
- **An extension is a pinned tool.** Its program has a version in `[tools]` and a checksum in the lock, like Node or uv.
- **The questions have a version.** An extension written for one version of urepo keeps working with the next.

Four things stay in the core, and no extension can change them: what a commit changed, the order of tasks, what can be skipped, and the two rules of a deploy.

## What urepo does not do

- **It does not build code.** Cargo, npm, and uv do. urepo calls them.
- **It does not host anything.** A deploy extension talks to Railway, Cloudflare, or AWS.
- **It does not look inside a project.** It caches a task of a project, and splits a large one into shards. It does not cache one test file at a time.
- **It does not know when two running services depend on each other.** When `a` and `b` share a database, a deploy of one can break the other. `needs` makes their tests run together, and that is all.
- **It does not undo a database migration.** A rollback runs an older build again.
- **It does not pick version numbers or publish packages.** A deploy extension can do that for a library.
- **It does not make a temporary environment for each pull request.** A deploy extension can, on a host that has them.
- **It ships with one forge, GitHub.** A different forge is an extension that someone has to write.
