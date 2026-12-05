# Releases

A release moves one project in one environment to a commit. urepo compares the desired commit with the live commit, and applies the change when two gates pass. An extension holds all state, so you operate no release server. The built-in `github` extension holds the state in GitHub.

The example in [`examples/release`](../../examples/release) has three environments and a release that prepares its checkout. Each `urepo release` command reads the state through the extension. [Releases on GitHub](#releases-on-github) tells what the `github` extension needs.

## Environments

The environments in `.urepo/urepo.toml` form one chain. One environment names its source branch in `source`. Each other environment names the environment before it in `after`:

```toml
# .urepo/urepo.toml
[workspace]
name  = "harbor"
urepo = "202612.4.3"

[environment.dev]
source = "main"
auto   = true

[environment.qa]
after = "dev"

[environment.prod]
after = "qa"
```

## How a change moves to prod

A change goes to `dev` automatically, and a request moves it to `qa` and then to `prod`. This example uses the chain above and a project `hub`:

1. Merge the change into `main`. When its checks pass, urepo releases `hub` to `dev`, because `dev` has `auto = true`.
2. Request `hub@qa`. The request takes the commit that is live in `dev`.
3. Request `hub@prod`. The request takes the commit that is live in `qa`.

```bash
urepo release request hub@qa
urepo release request hub@prod
```

Use `urepo release status` between the steps to see the live commit of each environment.

### When you skip qa

A request for `prod` with a commit that was never live in `qa` releases nothing. The gate `after` holds the release, and the job of the request fails with this message:

```text
error: hub@prod: 7c1e0d4a9b1f6e2d8c3b5a4f9e0d1c2b3a4f5e6d was never live in qa: release hub@qa first (urepo release request hub@qa --commit 7c1e0d4a9b1f6e2d8c3b5a4f9e0d1c2b3a4f5e6d)
```

Do one of these steps:

- Release the commit to `qa` first, with the command that the message gives. Then request `hub@prod` again.
- Waive the gate with a reason. See [The two gates](#the-two-gates).

### What a release ships

A release ships its project, each project in the folder of that project, and each project that these projects depend on. A commit that changes one of these projects changes the release. The `checks` gate examines each of these projects.

Thus one release can deploy a full product. For example, `apps/cloud` holds the projects `apps/cloud/api`, `apps/cloud/web`, and `apps/cloud/infra`. Give release tables only to `apps/cloud`, and let its `apply` command deploy all three. A change to `apps/cloud/web` then changes `apps/cloud@dev`. When you want to release a part alone, give that part its own release tables.

### A shared package with two projects

A project is behind when `main` has commits after the live commit that change a project that the release ships. In this example, `hub` and `web` depend on `packages/shared`, and a commit changes only `packages/shared`:

1. urepo releases `hub` and `web` to `dev`, because the commit changes a project that each of them depends on.
2. You request `hub@qa`, and you do not request `web@qa`.
3. `urepo release status` then shows that `web` is one commit behind in `qa`, and names `packages/shared`:

```text
project  environment  live          behind               desired       requested by
hub      dev          9f2b7c10d3e4  0                    9f2b7c10d3e4
hub      qa           9f2b7c10d3e4  0                    9f2b7c10d3e4  mara
web      dev          9f2b7c10d3e4  0                    9f2b7c10d3e4
web      qa           7c1e0d4a9b1f  1 (packages/shared)  7c1e0d4a9b1f  mara
```

To release each project that is behind in `qa`, request `all@qa`:

```bash
urepo release request all@qa
```

## The desired commit

The desired commit of a release comes from one of two sources:

- An environment with `auto = true` releases the newest commit of the main branch that passes its checks. That commit must change a project that the release [ships](#what-a-release-ships). urepo never looks at commits older than the live commit. Thus a failed commit never moves the project back.
- Each other environment releases the commit of the newest request.

### Requests

A request asks for one release, or for each release of one environment, on the main branch. It can name a commit and a gate to waive.

- The newest request that names the release is the request. What became of it has no effect, so a request whose job failed also counts.
- A request for `all@<environment>` names each project that has a release table for that environment. Each project keeps its own gates and its own job.
- The account that made the request is the account that asked.

Use `urepo release request` to request a release:

```bash
urepo release request hub@prod                    # the commit live in qa
urepo release request hub@prod --commit 7c1e0d4a  # a commit of main
urepo release request all@qa                      # each project that is behind in qa
```

urepo makes sure that a commit you name is on the main branch, and writes its full hash. A request for a commit that is not on the main branch desires nothing.

A request without a commit takes the commit that was live in the preceding environment when the request was made. A later release to the preceding environment does not change the request. In the first environment, such a request takes the newest commit that changes the project and passes its checks.

To roll back, request an earlier commit.

## The live commit

After an `apply` succeeds, urepo writes a deployment for the project, the environment, and the commit, with the status `success`. When a request set the commit, the deployment names the request.

The live commit is the commit of the newest deployment of the project in the environment whose newest status is `success`.

When `prepare` or `apply` fails, urepo writes the same deployment with the status `failure`. The commit that was live before stays live. `urepo release list hub@prod` prints these deployments and their statuses, newest first.

### Failed attempts

A failed attempt holds the release of its commit. urepo does not try that commit again by itself.

- In an environment that takes requests, a new request for the same commit releases it again.
- In an automatic environment, urepo releases the next newer commit of the project that passes its checks.

`urepo release status` shows such a release as held by `failed attempt`.

## Which releases are behind

`urepo release status` prints one row for each project and environment. The `behind` column counts the commits of the main branch after the live commit that change a project that the release [ships](#what-a-release-ships).

- `0` means that the live commit has each such change.
- A name in parentheses is a project outside the folder of the release that those commits change.
- The column is empty when no commit is live.

urepo counts the commits in the git history of your clone. Thus get the newest commits of the main branch first, and use a clone with the full history.

## The two gates

| Gate | Passes when |
| --- | --- |
| `checks` | Each cached task of each project that the release [ships](#what-a-release-ships) has a `trusted` store record at the target commit |
| `after` | The target commit is live, or was live at any time, for the project in the preceding environment |

Thus a rollback to a commit that was live in the preceding environment passes `after`. A request for a commit that the preceding environment replaced later also passes `after`.

A request can waive `after` with a reason. You cannot waive `checks`.

```bash
urepo release request hub@prod --commit 7c1e0d4a --override after --reason "qa is down"
```

`after` holds a project that has no release in the preceding environment, until its release table tells what it follows:

- `after = "<environment>"` names an earlier environment that the project releases to.
- `after = false` follows no environment, so the project has no `after` gate. Only a release table can set `after = false`.

A gate that holds a release makes the job of its request fail. A release that no request asked for stays held, and no job fails. `urepo release status` and the summary of the release workflow show each held release.

## Release tables

A `[release]` table makes a project take part in each environment. Use `{environment}` when the command must know the environment:

```toml
# gateway/urepo.toml
[release]
apply   = "sh tools/release/gateway {environment} {commit} {from}"
plan    = "sh tools/release/gateway --plan {environment} {commit} {from}"
prepare = ["bundle"]
runner  = "ubuntu-24.04"
```

A `[release.<environment>]` table makes a project take part in one environment. Use these tables when the environments need different keys, or when the project skips an environment. A file has `[release]` or `[release.<environment>]` tables, not both. Only a `[release.<environment>]` table can have `after`.

### apply and plan

urepo runs `apply` and `plan` with `sh -c` in the workspace root. It replaces these placeholders first:

| Placeholder | Value |
| --- | --- |
| `{project}`, `{environment}` | The project and the environment of the release |
| `{commit}` | The target commit |
| `{from}` | The commit that was live before the release, or empty when no commit was live |

`use = "pulumi"` gives `plan` and `apply` to the built-in `pulumi` extension.

`plan` and `apply` deploy the files of the target commit:

- When the workspace is at the target commit, they run in the workspace.
- When it is not, urepo checks out the target commit in `.urepo/local/trees/`, runs them there, and then deletes that tree. Thus a clone needs the full history (`fetch-depth: 0`).

### prepare

`prepare` lists tasks that run in that checkout before `plan` and `apply`. Thus the commands find the files that the tasks make. urepo loads the checkout as its own workspace, so the tasks are those of the target commit. The tasks that they wait for run first. When a task of `prepare` fails, the release fails before `apply` runs, and a plan fails too.

### The environment of release commands

Release commands and extensions get the full environment of the caller. The tools that the lock pins for the project come first on `PATH`, as with `urepo exec`.

- urepo removes the token of the extension that holds the releases from this environment, and from the tasks of `prepare`. For the `github` extension, the variables are `GITHUB_TOKEN` and `GH_TOKEN`. The token of the release job can write deployments, and a deployment tells what is live.
- urepo installs a locked tool that the machine does not have. When it cannot install a tool, the release stops before it applies anything.

### runner

`runner` is the runner label of the job that applies the release. The default is `ubuntu-latest`.

## Pulumi

`use = "pulumi"` releases the Pulumi project in the folder of the project. The Pulumi stack for each environment has the name of the environment.

- Each `pulumi` command runs without prompts. It gets the environment of the caller without the token of the release job.
- That environment names the backend, with `PULUMI_BACKEND_URL`, such as an S3 bucket for a state that you manage. It also holds the passphrase or the key for secrets.
- Pin `pulumi` in `[tools]` so that each release uses the same version, or put it on the `PATH`.

The two commands do these steps:

- `plan` runs `pulumi install`, `pulumi stack select <environment> --create`, and `pulumi preview --refresh`. It shows one step for each resource that the preview changes. Thus a change made outside Pulumi also shows as a step.
- `apply` runs the same first two commands, then `pulumi up --refresh`.

## Releases on GitHub

The `github` extension keeps each request and each deployment in GitHub, and generates the release workflow. Each `urepo release` command then needs `GITHUB_TOKEN` or `GH_TOKEN`. A different extension can keep the same state in a different service. See [Extensions](extensions.md#github).

### Dispatches

A request is a run of the release workflow that `workflow_dispatch` starts on the main branch. A person who can dispatch a workflow can request a release. That permission is the authorization.

`urepo release request` dispatches the workflow. You can also dispatch it from the Actions page, with these inputs:

| Input | Values |
| --- | --- |
| `project` | A list: `all`, then each project that has a release table |
| `environment` | A list: each environment, in chain order |
| `commit` | A commit of the main branch, or empty for the commit that is live in the preceding environment |
| `override` | A list: `none` or `after` |
| `reason` | The reason for the waiver. `after` needs one |

The `run-name` of the workflow writes the inputs into the name of the run, such as `release hub@prod 7c1e0d4a9b1f`. A waiver adds `override after because <reason>` to the name. urepo reads the name back through the Actions runs API. A run on a different branch, and a run with a name that asks for a different release, do not count.

GitHub keeps the options of each list in the workflow file. Thus run `urepo config workflows` after you add a project with a release table, or an environment.

### GitHub deployments

urepo records each attempt as a GitHub deployment:

- The environment is the name of the urepo environment, such as `prod`.
- The task is `urepo:<project>`.
- The ref is the commit, and the status is `success` or `failure`.
- When a request set the commit, the payload names the run of the request.

### The release workflow

`release.yml` runs after each run of the check workflow for a push to the main branch, and on each dispatch. The conclusion of the check run has no effect, because the `checks` gate examines the tasks of each release.

The workflow has two jobs:

1. `pending` runs `urepo ci apply --list`. The command lists each release whose desired commit is not live, whose gates pass, and that no failed attempt holds. It writes the table of `urepo release status` to the summary of the job, with the reason for each held release.
2. `apply` runs `urepo ci apply <project>@<environment>` for each listed release, in the concurrency group `urepo-<environment>-<project>`. Each run calculates the desired commit, the live commit, and the gates again. When a gate holds the release by then, the run reports it as held, and the job succeeds.

On a dispatch, `pending` fails when a gate or a failed attempt holds a release that the dispatch asks for. It also fails when a dispatch for one project desires nothing. The message tells the reason and the next step. With `all`, a held project makes `pending` fail, and the `apply` jobs of the other projects run.

Each `apply` job runs on the `runner` of the release table. It runs in the GitHub environment of the urepo environment, with `deployment: false`. That GitHub environment has the name of the urepo environment, unless `[environment.<name>] github` gives a different name:

```toml
[environment.prod]
after  = "qa"
github = "aws-prod"
```

- Put the deployment credentials in these GitHub environments.
- Limit each of these GitHub environments to the main branch. Then a dispatch of a changed workflow on a different branch cannot get the credentials.

[Continuous integration](../guides/ci.md#generated-workflows) tells how urepo generates the workflow. [Commands](../reference/cli.md#release) gives the output of each `urepo release` command.
