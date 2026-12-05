# Extensions

An extension teaches urepo a language, a host, a forge, or a way to run local services. Most extensions are a few lines in `urepo.toml`. An extension that must read or compute something is a small program.

## The extensions that ship

These extensions are in the urepo that you install. There is nothing more to install.

| Extension point | What it tells urepo | Extensions |
| --- | --- | --- |
| Language | Which folders are projects, what each one needs, and which tasks it has | `urepo-lang-rust-cargo`, `urepo-lang-python-uv`, `urepo-lang-js-npm` |
| Deploy | How to make a build, and how to make an environment run it | `urepo-deploy-railway`, `urepo-deploy-wrangler`, `urepo-deploy-pulumi` |
| Forge | Where the checks run, and where the record of the deploys lives | `urepo-forge-github` |
| Services | How to start and stop the services of a project | `urepo-services-compose` |

The name of an extension says what you write in `urepo.toml`. `urepo-deploy-railway` is `deploy = "railway"`. `urepo-lang-python-uv` is `lang = "python"`, for a project that uses uv.

## A language in the file

A `[lang.<name>]` table adds a language. `detect` names the file that marks a project of that language:

```toml
[lang.go]
detect = "go.mod"

[lang.go.task]
build = "go build ./..."
test  = "go test ./..."
lint  = "go vet ./..."
```

Now each folder with a `go.mod` is a Go project, with three tasks.

## A deploy in the file

A `[deploy.<name>]` table adds a deploy extension. It has the keys of [your own commands](builds.md#build-with-your-own-commands): `build`, `keep`, `run`, and `verify`.

```toml
[deploy.fly]
build = ["docker build -f {context}/{project}/Dockerfile -t registry.fly.io/{project}:{commit} {context}", "docker push registry.fly.io/{project}:{commit}"]
run   = "fly deploy --app {project}-{environment} --image registry.fly.io/{project}:{commit}"
```

A project then says `deploy = "fly"`.

## An extension as a program

A program is for a language or a deploy that must read or compute, such as a language that reads `needs` from a manifest. Pin the program in `[tools]`, as any other tool:

```toml
[tools]
urepo-lang-go = "1.4.0"
```

urepo finds the program by its name, `urepo-lang-go`. It starts the program, writes one question to it as JSON, and reads one answer. A program can be a Language or a Deploy extension. The Forge and Services extensions are built into urepo only.

### The questions

| Extension point | The questions |
| --- | --- |
| Language | `find`: which folders are projects, and what does each one need? `tasks`: which tasks does this project have? |
| Deploy | `build`: make a build of this project at this commit, and say where it lives. `run`: make this environment run this build. `verify`: check that the environment works. Each question gets `{context}` |

This is a `find` question:

```json
{"ask": "find", "root": "/work/acme", "folders": [".", "a", "b", "c", "d"], "version": 1}
```

This is its answer:

```json
{
  "version": 1,
  "workspaces": [{"path": ".", "files": ["pyproject.toml", "uv.lock"], "lockfile": "uv.lock", "stub": ["pyproject.toml"], "keep": ["~/.cache/uv"], "install": "uv sync --frozen", "made": [".venv"]}],
  "projects": [{"path": "a", "workspace": ".", "needs": [{"path": "d", "from": "a/pyproject.toml"}], "locked": "9f2c41"}],
  "read": ["pyproject.toml", "uv.lock", "a/pyproject.toml"]
}
```

| Field | Meaning |
| --- | --- |
| `folders` | The folders where the extension can look |
| `version` | The version of the questions |
| `workspaces[].files` | The root files of the workspace. `{context}` holds them, and each task of a member reads them |
| `workspaces[].lockfile` | The root file that locks the packages |
| `workspaces[].stub` | The files that `{context}` holds of each other member of the workspace |
| `workspaces[].keep` | The folders that a CI job keeps between runs |
| `workspaces[].install` | The command that installs the dependencies of the workspace |
| `workspaces[].made` | The folders that `install` makes, such as `.venv` |
| `projects[].workspace` | The workspace of the project |
| `projects[].needs` | The folder of each project that the project needs, and the manifest that says so |
| `projects[].locked` | A value for the locked packages that the project uses |
| `read` | The files that the answer comes from. urepo asks again only when one of them changes |

The answer to `tasks` gives each task with its command, its `after`, its `outputs`, where it comes from, and the tools that it reads:

```json
{"name": "test", "run": ["uv run --locked pytest"], "after": ["^test"], "outputs": [], "from": "python", "tools": ["python", "uv"]}
```

### Rules for a program

- urepo asks `find` one time for each run, and not one time for each project. It keeps the answer until a file that the extension read changes.
- A program is a pinned tool. It has a version in `[tools]` and a checksum in the lock.
- The questions have a version. An extension for one version of urepo works with the next version.

## What an extension cannot change

Four things stay in urepo:

- What a commit changed.
- The order of tasks.
- What urepo can skip.
- The [two rules of a deploy](environments.md#the-two-rules).
