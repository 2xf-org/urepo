# Configuration and variables

This page lists each configuration file of urepo, each key, and each environment variable. urepo reads five kinds of TOML files:

| File | Path | Written by |
| --- | --- | --- |
| Root file | `.urepo/urepo.toml` | You |
| Project file | `<folder>/urepo.toml` | You |
| Lock file | `.urepo/urepo.lock` | `urepo` |
| Extension file | `.urepo/extensions/<name>.toml` | You |
| Tool file | `.urepo/tools/<tool>.toml` | You |

The `github` extension also reads three optional YAML files: `.urepo/github/steps.yml`, `.urepo/github/env.yml` and `.urepo/github/release-env.yml`. See [GitHub files](#github-files).

These rules apply to all files:

- An unknown key is an error. The message names the file, the line, and the nearest valid key.
- A key that urepo removed is an error. The message tells what to do in its place.
- urepo reports all problems of all files together.
- A path is relative to the file that states it. In `.urepo/urepo.toml`, a path is relative to the workspace root.

## Value formats

| Kind | Rules | Examples |
| --- | --- | --- |
| Name | ASCII letters, digits, `-`, `_`, and `.`. It starts with a letter or a digit. Each segment has a maximum of 64 characters, and `/` joins the segments of a project name | `hub/api`, `test`, `prod` |
| Variable name | An ASCII letter or `_`, then letters, digits, or `_` | `HUB_ENVIRONMENT` |
| Exact version | Starts with a digit, then letters, digits, `.`, `-`, and `+`. No ranges and no wildcards | `3.11.14`, `0.1.0` |
| Size | A whole number and a unit, with no space. The units are `B` to `TB` (decimal) or `KiB` to `TiB` (binary) | `"40GB"`, `"512MiB"` |
| Commit | 4 to 64 lowercase hexadecimal digits | `7c1e0d4a9b1f` |

## Root file

```toml
# .urepo/urepo.toml
[workspace]
name       = "cloud"
urepo      = "202612.4.3"
roots      = ["apps/service", "apps/misc", "packages"]

[tools]
node   = "24.18.0"
python = "3.11.14"
uv     = "0.10.9"

[store]
remote      = "s3://acme-urepo"
keep        = "40GB"
credentials = "roles"

[github]
check = "CI Ready"

[runner.linux-8cpu]
platform = "linux-x86_64"

[environment.dev]
source = "main"
auto   = true

[environment.qa]
after = "dev"

[environment.prod]
after  = "qa"
github = "aws-prod"
```

| Table | Key | Type | Default | Meaning |
| --- | --- | --- | --- | --- |
| top level | `ambient` | list | `[]` | Caller variables that each task gets without a hash. Write this list before the first table |
| `[workspace]` | `name` | string | required | The name of the workspace, used in the names of stacks and networks |
| | `urepo` | string | required | The exact version of `urepo`. An installed `urepo` of a different version downloads and runs this version |
| | `skip` | list | `[]` | Extensions that look for no projects, such as `["uv"]` |
| | `roots` | list | `[]` | Folder prefixes that urepo removes from project names |
| | `runner` | string | `"ubuntu-latest"` | The CI runner label of each task without its own `runner`, such as a larger runner of the organization |
| `[tools]` | tool name | string | none | The exact version of a tool: `python`, `node`, `uv`, `pnpm`, `bun`, `pulumi`, `railway`, or a tool file. urepo refuses `rust` |
| `[env]` | variable name | string | none | A variable that each task gets. The key holds its value |
| `[store]` | `remote` | string | none | `s3://bucket` or `s3://bucket/prefix` |
| | `keep` | string | `"20GB"` | The maximum size of the local store |
| | `credentials` | string | `"roles"` | How the generated workflows get access to the bucket: `"roles"` for AWS IAM roles, or `"keys"` for static keys from secrets. See [The store](../guides/ci.md#the-store) |
| `[github]` | `check` | string | `"result"` | The display name of the `result` job of the check workflow, which a branch ruleset requires. The `github` extension reads this table |
| `[runner.N]` | `platform` | string | required | The platform of the runner label `N`, such as `"linux-x86_64"`. Each task on the label gets this platform, unless the task sets its own `platform` |
| `[environment.N]` | `source` | string | none | The source branch of the first environment. Exactly one environment sets it |
| | `after` | string | none | The preceding environment in the chain. The gate `after` compares with its live commit |
| | `auto` | bool | `false` | Release the commits that pass their checks without a request |
| | `github` | string | the name of the environment | The name of the GitHub environment in which the release jobs of this environment run |

The root file can also hold any table of a project file: `[project]`, `[task.N]`, `[stack]`, `[release]`, or `[release.N]`. Such a table makes the workspace root a project.

### GitHub files

The `github` extension copies two optional files into the workflows that it generates. urepo makes sure that each file is YAML of the correct kind, and does not examine its contents.

| File | Contents | Where it goes |
| --- | --- | --- |
| `.urepo/github/steps.yml` | A YAML list of GitHub Actions steps | Each `run` job of `check.yml` and each `apply` job of `release.yml`, before the step that runs urepo |
| `.urepo/github/env.yml` | A YAML mapping of variable names to values | The `env` block of each workflow |
| `.urepo/github/release-env.yml` | A YAML mapping of variable names to values | The `env` of the step that applies each release, where the secrets of its GitHub environment are available |

Run `urepo config workflows` after each change to these files. [Steps and variables of your repository](../guides/ci.md#steps-and-variables-of-your-repository) gives examples.

## Project file

```toml
# apps/service/hub/api/urepo.toml
[project]
name     = "hub/api"
depends  = ["core"]
requires = ["hub/db"]

[tools]
python = "3.13.2"

[env]
HUB_ENVIRONMENT = "test"

[task.test]
run      = "node tools/testing/python.mjs hub-api"
after    = ["core:pyext"]
inputs   = [".", "^", "!docs/**"]
pass     = ["CI"]
runner   = "linux-8cpu"

[task.seed]
run     = "python tools/seed.py"
cache   = false
confirm = "Deletes and refills the local database"

[stack]
compose = "compose.yaml"
ports   = ["api", "db"]

[release.prod]
apply   = "tools/release/deploy {project} {commit}"
prepare = []
```

| Table | Key | Type | Default | Meaning |
| --- | --- | --- | --- | --- |
| `[project]` | `name` | string | from path | The name of the project |
| | `depends` | list | `[]` | More project dependencies |
| | `requires` | list | `[]` | Projects whose stacks start with this project |
| `[tools]` | tool name | string | none | Replaces the tool pin of the workspace |
| `[env]` | variable name | string | none | Replaces the `[env]` of the workspace for this project |
| `[task.N]` | `run` | string or list | required, except in a table that changes an inferred task | Commands that `sh -c` runs in the project folder |
| | `description` | string | none | The summary for `urepo task list` |
| | `after` | list | `[]` | The tasks that run first (`build`, `lib:build`, `^build`) |
| | `inputs` | list | `[".", "^"]` | Input patterns (`.`, `^`, glob, `!glob`, `/glob`, `!/glob`) |
| | `outputs` | list | `[]` | Output globs in the project folder |
| | `pass` | list | `[]` | Caller variables that the task gets. The key holds their values |
| | `secrets` | list | `[]` | Caller variables that the task gets, masked in the output. The key holds only their names, and the records stay local |
| | `ambient` | list | `[]` | Caller variables that the task gets. The key does not hold them. urepo adds the top-level `ambient` of the root file |
| | `cache` | bool | `true` | `false` runs the task each time and records nothing |
| | `local` | bool | `false` | `true` keeps the records only in the local store |
| | `confirm` | string | none | A question that urepo asks before the task runs |
| | `platform` | string | `"host"` | `"host"`, `"any"`, or the platform of a `runner` that GitHub does not host, such as `"linux-aarch64"`. It replaces the platform of a `[runner.N]` table. See [Which tasks run, and where](../guides/ci.md#which-tasks-run-and-where) |
| | `runner` | string | none | The CI runner label |
| | `job` | string | none | A CI job of its own. The task runs in the group `<group>/<job>`. See [One job for each product](../guides/ci.md#one-job-for-each-product) |
| | `cpus` | int | `1` | The number of processors that the task gets |
| `[stack]` | `compose` | string or list | `"compose.yaml"` | Compose files. urepo gives them to Compose in order, with the files of the other stacks that a command covers |
| | `profiles`, `ports` | list | `[]` | Compose profiles, and the names of the published ports |
| | `build` | bool | `false` | `true` builds the images of the Compose services on `up` |
| `[release]` or `[release.N]` | `use`, `apply`, `plan` | string | none | The name of an extension, or inline commands. `apply` is required without `use`. `[release]` applies to each environment, and `[release.N]` to environment `N` only |
| | `prepare` | list | `[]` | Tasks that run in the checkout of the release before `plan` and `apply` |
| | `runner` | string | `"ubuntu-latest"` | The CI runner label of the job that applies the release |
| | `after` | string or `false` | from environment | Only in `[release.N]`. An earlier environment that this release follows, or `false` to follow no environment |

These rules apply to tasks that an extension infers:

- `[task] lint = false` removes the inferred task `lint`.
- A `[task.N]` without `run` changes the inferred task with the same name. The keys that the table states replace the keys of the inferred task, and the other keys stay. For example, `[task.build] outputs = ["build"]` gives outputs to a `build` task whose outputs the extension cannot infer. A table that states `outputs` without `cache` makes the task cached.
- urepo refuses a `[task.N]` without `run` when no extension infers a task with that name.

A project file cannot have a top-level `ambient`. urepo refuses it and tells you to move its names to the `ambient` of each task that needs them.

## Lock file

```toml
# .urepo/urepo.lock
v = 1

[tools.node."24.18.0".linux-x86_64]
url  = "https://nodejs.org/dist/v24.18.0/node-v24.18.0-linux-x64.tar.gz"
hash = "sha256:7d19c04e55ab31f8e26c0d94a7b3f15e8c20d6a49b7e13f5c8a2d0e64b91f37a"

[tools.python."3.11.14".linux-x86_64]
url  = "https://github.com/astral-sh/python-build-standalone/releases/download/20251010/cpython-3.11.14+20251010-x86_64-unknown-linux-gnu-install_only.tar.gz"
tag  = "20251010"
hash = "sha256:0e5ad7a53b3d7a85df9a43e10a87fd1b6b3a2f4d60a1c7a9e2c5b86c71b0f2d4"
```

`urepo tool lock` is the only command that writes this file. For each platform, the file holds the archive address and its SHA-256 checksum (`sha256:`). For a tool that a release tag addresses, it also holds the tag. The platforms are `linux-x86_64`, `linux-aarch64`, `macos-x86_64`, `macos-aarch64`, `windows-x86_64`, and `windows-aarch64`.

## Extension file

```toml
# .urepo/extensions/go.toml
[extension]
name   = "go"
schema = 1

[detect]
file = "go.mod"

[task.test]
run = "go test ./..."
```

- `[extension] name` must be the same as the file name without `.toml`. It cannot be the name of a built-in extension or `explicit`.
- `[detect] file` is a file name without slashes.
- Each `[task.N]` gives a default task to each project that the extension detects.

## Tool file

A tool file defines one tool for `[tools]`, in the form of the built-in catalog. The name of the tool is the file name without `.toml`. It must be a valid name, and it cannot be `rust`.

```toml
# .urepo/tools/example-tool.toml
url       = "https://example.com/releases/download/v{version}/example-tool-v{version}-{target}.{format}"
checksums = "https://example.com/releases/download/v{version}/SHA256SUMS"

[platform.linux-x86_64]
target = "x86_64-unknown-linux-gnu"
format = "tar.gz"
bin    = ["example-tool-v{version}-{target}"]

[platform.windows-x86_64]
target = "x86_64-pc-windows-msvc"
format = "zip"
bin    = ["example-tool-v{version}-{target}"]
```

| Table | Key | Type | Default | Meaning |
| --- | --- | --- | --- | --- |
| top level | `url` | string | required | The address of an archive |
| | `checksums` | string | none | The address of the checksum file of the vendor, in the format that `sha256sum` writes. Without it, `urepo tool lock` downloads and hashes each archive |
| | `tags` | string | none | The GitHub repository (`owner/name`) whose release tags address the tool. It needs `checksums` |
| `[platform.N]` | `target` | string | required | The name of the platform in the addresses of the vendor |
| | `format` | string | required | `tar.gz` or `zip` |
| | `bin` | list | required | Folders of the unpacked archive that go first on `PATH`, in order. `.` is the root of the archive |

These rules apply to tool files:

- `url`, `checksums`, and each `bin` folder can use these placeholders: `{version}` (the version in `[tools]`), `{tag}` (its release tag), `{target}`, and `{format}`.
- With `tags`, `urepo tool lock` searches the 100 newest tags of the repository, newest first. It records the first tag whose checksum file lists the archive of the version. It skips a tag that has no checksum file.
- `N` is a platform in the form that the lock file uses, such as `linux-x86_64` or `macos-aarch64`. A tool runs only on the platforms that its file lists.
- A tool file with the name of a built-in tool replaces that tool, for example to download it from a mirror.

## Environment variables

| Variable | Role |
| --- | --- |
| `UREPO_CPUS`, `UREPO_ROOT`, `UREPO_PORT_<PROJECT>_<PORT>`, `UREPO_STACK_<PROJECT>` | urepo sets these variables for tasks. They give the processors of the task, the absolute path of the workspace root, the stack ports, and the Compose project names. [The variables of a task](../concepts/tasks.md#the-variables-of-a-task) gives all variables that a task gets |
| `UREPO_STORE_REMOTE` | `off` makes this process ignore `[store] remote`. Not set or empty leaves the remote store on. Any other value is an error. See [The remote store](../concepts/tasks.md#the-remote-store) |
| `UREPO_VERSION` | The release that `install.sh` and `install.ps1` install. Without it, they install the latest release |
| `UREPO_STORE_ACCESS_KEY_ID`, `UREPO_STORE_SECRET_ACCESS_KEY`, `UREPO_STORE_SESSION_TOKEN`, `UREPO_STORE_REGION`, `UREPO_STORE_ENDPOINT` | The key, the region, and a custom endpoint of the remote store. Each one replaces its `AWS_` variable. A release command does not see the key |
| `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_SESSION_TOKEN`, `AWS_REGION`, `AWS_DEFAULT_REGION`, `AWS_ENDPOINT_URL` | The key, the region (default `us-east-1`), and a custom endpoint of the remote store, when the `UREPO_STORE_` variables do not give them |
| `GITHUB_TOKEN`, `GH_TOKEN`, `GITHUB_REPOSITORY`, `GITHUB_API_URL` | The authentication for the GitHub REST API, the repository as `owner/name` (the default comes from the `origin` remote), and the API address |
| `GITHUB_ACTIONS`, `GITHUB_EVENT_NAME`, `GITHUB_REF`, `GITHUB_OUTPUT`, `GITHUB_STEP_SUMMARY` | The detection of a GitHub Actions runner. The event and the ref decide if a job writes `trusted` (only a push to the main branch does, see [The store](../guides/ci.md#the-store)). The matrix outputs. The step summary, where `urepo ci run` writes its task table and `urepo ci apply --list` writes the held releases |
| `UREPO_SEEDS`, `UREPO_SEED`, `UREPO_BLESS` | Test controls: the number of simulation seeds, the replay of one seed with its trace, and the update of snapshot and golden files |
