# Projects

A project is a folder that you test or deploy as one unit. urepo finds each project and each link between projects in the manifests, on every run. You write a project in `urepo.toml` only when you decide something about it.

## How urepo finds projects

A folder is a project when a language extension recognises it. For example, a folder with a `pyproject.toml` is a Python project.

| Language | `lang` | A project is |
| --- | --- | --- |
| Rust, with Cargo | `rust` | Each crate of a Cargo workspace |
| Python, with uv | `python` | Each uv package |
| JavaScript, with npm, pnpm, Yarn, or Bun | `js` | Each package |

To add a language, see [Extensions](extensions.md).

urepo looks in every folder of the repository. To stop it in some folders, write `ignore`:

```toml
ignore = ["vendor", "fixtures"]
```

When urepo cannot tell the language of a folder, or when two languages fit, write `lang`:

```toml
[project.a]
lang = "python"
```

## Names

A project has the name of its folder, such as `a`. urepo does not use the name in the manifest. When the folder has another name, `folder` gives the project the name of its table:

```toml
[project.web]
folder = "apps/web-frontend"
```

- When two folders have the same name, each project takes the shortest end of its path that is unique, such as `service/web` and `console/web`.
- The root of the repository is a project only when a language finds a manifest with tasks there. Its name is `name` in `urepo.toml`.

`urepo list` shows the name of each project. Type a name as urepo prints it:

| You type | It means |
| --- | --- |
| `a` | The project `a` |
| `a:test` | The task `test` of the project `a` |
| `a@qa` | A deploy of `a` to the environment `qa` |

## Links

A link says that one project needs another. urepo reads each link from a manifest, such as the path dependency in `a/pyproject.toml`:

```toml
[tool.uv.sources]
d = { path = "../d" }
```

A link has two effects:

- A change to `d` runs the tasks of `a` again.
- A build of `a` holds `d`.

When no manifest states a link, add it with `needs`. When urepo finds a link that you do not want, remove it with `without`:

```toml
[project.a]
needs   = ["d"]
without = ["b"]
```

What you write in the file always wins over what urepo finds.

## Workspaces

Each member of a workspace is a project: a crate, a uv package, or an npm package. A change to one crate tests that crate and the crates that need it. It does not test the whole workspace.

A change to the lockfile runs only the projects that use a changed package. When the language cannot tell which packages a project uses, the change runs every project of that lockfile.

`urepo list` shows the members that are not deployed as one row for their workspace:

```text
$ urepo list
project              lang     needs                           deploys with   tasks
admin                js       api-client packages/config ui   wrangler       build test lint dev
dashboard            js       api-client charts ui utils      wrangler       build test lint dev
engine (20 crates)   rust                                                    build test lint format
ml (5 packages)      python                                                  test lint
serve                python   common features                 railway        test lint
web (6 packages)     js                                                      build test lint +1
```

`urepo list engine` shows the projects of the workspace `engine`.

## See the source of a link

`urepo list a` shows each link and each task of `a`, with its source: a file or an extension:

```text
$ urepo list a
a   python   deploys with railway

needs   from
d       a/pyproject.toml

task   runs                           after   from     state
test   uv run --locked pytest         ^test   python   cached
lint   uv run --locked ruff check .           python   cached
```

## Errors

- A manifest that urepo cannot read fails its own project. Each project that needs it is `skipped`. Every other project runs.
- A `[project.<name>]` table that names no project is an error. The error lists the names that are close.
- A folder project with the name of the repository is an error.
- urepo reads only the `urepo.toml` at the root. A `urepo.toml` in a folder below the root is an error. Move its content into the root file.
