# Workspaces and projects

A workspace is a repository with the root file `.urepo/urepo.toml`. The workspace holds projects, and dependency edges connect the projects. urepo finds the projects and the edges itself, from the manifests and the `urepo.toml` files of the repository.

## The nine words

urepo uses nine words in its commands, configuration keys, messages, and docs. It uses no other words for these concepts.

| Word | Meaning |
| --- | --- |
| workspace | The repository root that holds `.urepo/urepo.toml` |
| project | A folder that owns files, and can have tasks, tools, a stack, and release tables |
| task | A named command, or a list of commands, of a project |
| store | The place that keeps task records and outputs by key, on the machine and in S3 |
| tool | A program at a pinned version, such as `node` or `uv`, that `.urepo/urepo.lock` locks |
| stack | The Docker Compose services of a project, on host ports of its worktree |
| environment | One step in a release chain, such as `dev`, `qa`, or `prod` |
| release | The move of a project in an environment to a commit |
| extension | A built-in or local part of urepo that finds projects, tasks, inputs, or release steps |

## Addresses

Each project, task, and release has an address. An address needs no quotes in a shell.

| Form | Example | Selects |
| --- | --- | --- |
| `<project>` | `hub/api` | One project. A prefix such as `hub` selects `hub` and each project below it, such as `hub/api` |
| `<project>+` | `hub/api+` | The same projects, and each project that they depend on, directly or not |
| `<project>:<task>` | `hub/api:test` | One task of a project |
| `<project>@<environment>` | `hub/api@prod` | The release of one project in one environment |

A command without a target selects the project of the current folder and each project below it. At the workspace root, a command without a target selects the whole workspace.

## How urepo finds the workspace

urepo goes up from the current folder to the nearest `.urepo/urepo.toml` that has a `[workspace]` table. That folder is the workspace root.

## How urepo finds projects

A folder is a project when one of these conditions is true:

- An extension detects the folder from a manifest, such as `Cargo.toml`, `pyproject.toml`, `package.json`, or `pnpm-workspace.yaml`. The manifest can be in a language workspace, or it can stand alone.
- The folder holds a `urepo.toml` with a `[project]` table.

A `urepo.toml` without a `[project]` table, in a folder that no extension detects, is an error. Thus urepo never ignores a stray file without a message.

urepo walks the workspace one time for each command. The walk skips the files that git ignores, hidden folders, `node_modules`, and nested workspaces. Each extension looks for its manifests in the folders of the walk.

urepo keeps one result between commands: the output of `cargo metadata`, in `.urepo/local/cargo-metadata.json`. It uses this output again while each `Cargo.toml` and `Cargo.lock` that the output came from has the same hash.

## Project names

The default name of a project is its path from the workspace root. urepo removes a matching prefix of `[workspace] roots` from this path. For example, with `roots = ["apps"]`, the folder `apps/api` is the project `api`. `[project] name` sets a different name.

A project table in `.urepo/urepo.toml` makes the workspace root a project. These tables are `[project]`, `[task.<name>]`, `[stack]`, and `[release.<name>]`. The root project has the name in `[workspace] name`. `[project] name` can set a different name.

## What a project owns

A project owns each file in its folder that git does not ignore. It does not own the files of the projects below it, or the files in `.urepo/`.

## Dependency edges

Edges come from two sources:

- The dependencies that the manifests declare, which the extensions read.
- The project names in `[project] depends`.

A cycle between projects, or between tasks, is an error. urepo finds it before any task runs.

To see the projects, the edges, and the tasks, use these commands:

```bash
urepo project list
urepo project show hub/api
urepo task list
```
