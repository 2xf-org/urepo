# The file

`urepo.toml` at the root of the repository holds what you decide. urepo finds the projects, their links, and their tasks by itself on every run. This page lists every key of the file.

urepo reads only the `urepo.toml` at the root. A `urepo.toml` in a folder below the root is an error. A key that is not on this page is an error, and the error names the fix.

```toml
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
```

## Top level

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `name` | string | Required | The name of the repository |
| `urepo` | string | Required | The exact version of urepo that the repository uses. See [Tools](../guides/tools.md#pin-urepo) |
| `environments` | list of strings | No environments | The environments, in order. The first one takes each merge. Each later one takes what the one before it runs |
| `ignore` | list of strings | No folders | Folders where urepo does not look for projects |
| `passthrough` | list of strings | No variables | Variables of your shell that every task gets. A new value does not run a task again |
| `[env]` | table of strings | No variables | Variables and their values that every task gets |

## `[environment.<name>]`

The settings of one environment. `<name>` must be in `environments`. The table is optional. See [Environments](../guides/environments.md).

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `approve` | list of strings | No approval | The logins of the people who can approve a deploy to the environment |
| `auto` | boolean | `false` | Deploy each build when the environment before runs it, and its `verify` passed |

## `[tools]`

A table of strings: a tool name, and its exact version. The name is a tool that urepo knows, a `[tool.<name>]`, or an extension program, such as `urepo-lang-go`. See [Tools](../guides/tools.md).

## `[tool.<name>]`

A program that urepo does not know.

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `url` | string | None | The address of its archive. It can hold `{version}` and `{target}`, which urepo replaces with the pinned version and the platform |
| `programs` | list of strings | None | The names of its programs |

## `[check]`

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `tasks` | list of strings | No tasks | The tasks that a pull request must pass |
| `runner` | string | `ubuntu-latest` | The CI runner of every job |

## `[cache]`

A bucket that shares task results with every laptop. The table is optional. See [CI](../guides/ci.md#share-the-cache-with-a-bucket).

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `bucket` | string | None | The `s3://` address of the bucket |
| `endpoint` | string | None | The address of the S3 service |

## `[lang.<name>]`

A language that urepo does not ship, or the tasks of a language that it ships. See [Extensions](../guides/extensions.md#a-language-in-the-file).

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `detect` | string | None | The file name that marks a project of the language |
| `[lang.<name>.task]` | table of [tasks](#tasks) | No change | Tasks that every project of the language gets |

## `[deploy.<name>]`

A deploy extension in the file. A project uses it with `deploy = "<name>"`. See [Builds](../guides/builds.md#build-with-your-own-commands).

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `build` | string or list of strings | No build | The commands that make a build, one time for each commit |
| `keep` | list of strings | No files | The files that `build` makes and `run` needs |
| `run` | string or list of strings | None | The commands that put the build in one environment |
| `verify` | string or list of strings | No check | The commands that check the environment after each `run` |
| `secrets` | list of strings | No secrets | Secrets of the forge that the deploy commands get. A deploy command never gets the token of the forge |

## `[project.<name>]`

What you decide for one project. `<name>` must be a project. See [Projects](../guides/projects.md).

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `folder` | string | The folder with the name of the table | The folder of the project, when the name of the folder is not the name of the project |
| `deploy` | string or table | Not deployed | How the project is deployed: `railway`, `wrangler`, `pulumi`, a `[deploy.<name>]`, or an extension in `[tools]`. A table gives the project its own commands |
| `needs` | list of strings | No links | Projects that this project needs, when no manifest says so |
| `without` | list of strings | No links | Links that urepo found and that you do not want |
| `lang` | string | The language that urepo finds | `rust`, `python`, `js`, or a `[lang.<name>]` |
| `[project.<name>.task]` | table of [tasks](#tasks) | No change | Tasks that only this project has. `test = false` removes a task that the language gives |
| `[project.<name>.tools]` | table of strings | The versions of `[tools]` | Tool versions that only this project has |

### `[project.<name>.deploy]`

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `use` | string | None | The deploy extension, as `deploy` names it |
| `build` | string or list of strings | No build | The commands that make a build, one time for each commit |
| `keep` | list of strings | No files | The files that `build` makes and `run` needs |
| `run` | string or list of strings | None | The commands that put the build in one environment |
| `verify` | string or list of strings | No check | The commands that check the environment after each `run` |
| `secrets` | list of strings | No secrets | Secrets of the forge that the deploy commands get, also with `use`. A deploy command never gets the token of the forge |
| `after` | list of strings | No projects | Projects whose deploy to an environment ends before this deploy to that environment starts. It makes no link |
| Other keys | string | None | Keys of the extension that `use` names, such as `service`, `image`, and `dockerfile` of [Railway](../guides/railway.md#keys) |

In a command, urepo puts `{project}`, `{commit}`, `{environment}`, `{from}`, and `{context}` in place. See [Builds](../guides/builds.md#build-with-your-own-commands).

### `[project.<name>.services]`

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `compose` | string | No services | The Compose file, in the folder of the project |
| `ports` | list of strings | No ports | The names that get a port on your machine |
| `with` | list of strings | No projects | The projects whose services this project runs with |

See [Services](../guides/services.md).

## Tasks

A task is a string, a list of strings, or a table. A string or a list is the command of the task. A table has these keys:

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `run` | string or list of strings | Required for a new task | The command, or a list of commands |
| `after` | list of strings | The `after` of the language, or nothing | Tasks that finish first: `build`, `^build`, or `d:build` |
| `inputs` | list of strings | The files of the project and of the projects that it needs | Paths and patterns with `*` and `**` to add. A path is from the folder of the project, or from the root of the repository with a leading `/`. A leading `!` leaves files out |
| `outputs` | list of strings | No files | The files that the task writes. urepo keeps them, and restores them when the task is cached |
| `env` | list of strings | No variables | Variables of your shell that the task gets. A new value runs the task again |
| `secrets` | list of strings | No variables | Variables of your shell that the task gets, hidden in the output |
| `services` | boolean | `false` | Start the services of the project before the task |
| `shards` | whole number, 1 or more | `1` | Split the task over this number of CI jobs |
| `retries` | whole number, 0 or more | `0` | Run the task again when it fails, this number of times |
| `runner` | string | The runner of `[check]` | The CI runner of the task |

See [Tasks](../guides/tasks.md).
