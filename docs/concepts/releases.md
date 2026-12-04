# Releases

A release moves one project in one environment to a commit. urepo compares the desired commit with the live commit, and applies the change when two gates pass. GitHub holds all state: a request is a run of the release workflow, and a GitHub deployment records what is live. Thus you operate no release server, and the release workflow needs only its own `github.token`.

The example in [`examples/release`](../../examples/release) has three environments and a release that prepares its checkout. Each `urepo release` command reads GitHub and needs `GITHUB_TOKEN` or `GH_TOKEN`.

## Environments

The environments in `.urepo/urepo.toml` form one chain. One environment names its source branch in `source`. Each other environment names the environment before it in `after`:

```toml
# .urepo/urepo.toml
[workspace]
name  = "harbor"
urepo = "202612.4.2"

[environment.dev]
source = "main"
auto   = true

[environment.qa]
after = "dev"

[environment.prod]
after = "qa"
```

## The desired commit

The desired commit of a release comes from one of two sources:

- An environment with `auto = true` releases the newest commit of the main branch that passes its checks. That commit must change the project, or a project that it depends on. urepo never looks at commits older than the live commit. Thus a failed commit never moves the project back.
- Each other environment releases the commit of the newest request.

### Requests

A request is a run of the release workflow that `workflow_dispatch` started on the main branch. It has the inputs `project`, `environment`, and `commit`. The `run-name` of the workflow writes these inputs into the name of the run, such as `release hub@prod 7c1e0d4a9b1f`. urepo reads the name back through the Actions runs API.

- The newest matching run is the request. Its conclusion has no effect, so a failed or cancelled run also counts.
- A run on a different branch does not count.
- A run whose name asks for a different release does not count.
- The account that started the run is the account that asked.

A person who can dispatch a workflow can request a release. That permission is the authorization.

Use `urepo release request` to request a release:

```bash
urepo release request hub@prod                    # the commit live in qa
urepo release request hub@prod --commit 7c1e0d4a  # a commit of main
```

Without `--commit`, the request names the commit that is live in the preceding environment. urepo makes sure that the commit is on the main branch, writes its full hash, and dispatches the release workflow. You can also dispatch the workflow from the Actions tab with the same inputs. A request for a commit that is not on the main branch desires nothing.

To roll back, request an earlier commit.

## The live commit

After an `apply` succeeds, urepo writes a GitHub deployment:

- The environment is the name of the urepo environment, such as `prod`.
- The task is `urepo:<project>`.
- The ref is the commit, and the status is `success`.
- When a request set the commit, the payload names the run of the request.

The live commit is the commit of the newest deployment of that environment and task whose newest status is `success`.

When `prepare` or `apply` fails, urepo writes the same deployment with the status `failure`. The commit that was live before stays live. `urepo release list hub@prod` prints these deployments and their statuses, newest first.

### Failed attempts

A failed attempt holds the release of its commit. urepo does not try that commit again by itself.

- In an environment that takes requests, a new request for the same commit releases it again.
- In an automatic environment, urepo releases the next newer commit of the project that passes its checks.

`urepo release status` shows such a release as held by `failed attempt`.

## The two gates

| Gate | Passes when |
| --- | --- |
| `checks` | Each cached task of the project, and of the projects that it depends on, has a `trusted` store record at the target commit |
| `after` | The target commit is live, or was live at any time, for the project in the preceding environment |

Thus a rollback to a commit that was live in the preceding environment passes `after`. A request for a commit that the preceding environment replaced later also passes `after`.

A request can waive `after` with a reason. You cannot waive `checks`.

```bash
urepo release request hub@prod --commit 7c1e0d4a --override after --reason "qa is down"
```

The waiver is in the name of the run: `release hub@prod 7c1e0d4a override after because qa is down`.

`after` holds a project that has no release in the preceding environment, until its release table tells what it follows:

- `after = "<environment>"` names an earlier environment that the project releases to.
- `after = false` follows no environment, so the project has no `after` gate. Only a release table can set `after = false`.

## Release tables

A project joins an environment with a `[release.<environment>]` table:

```toml
# gateway/urepo.toml
[release.prod]
apply   = "sh tools/release/gateway {environment} {commit} {from}"
plan    = "sh tools/release/gateway --plan {environment} {commit} {from}"
prepare = ["bundle"]
runner  = "ubuntu-24.04"
```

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

- urepo removes `GITHUB_TOKEN` and `GH_TOKEN` from this environment, and from the tasks of `prepare`. The token of the release job can write deployments, and a deployment tells what is live.
- urepo installs a locked tool that the machine does not have. When it cannot install a tool, the release stops before it applies anything.

### runner

`runner` is the runner label of the job that applies the release. The default is `ubuntu-latest`.

## Pulumi

`use = "pulumi"` releases the Pulumi project in the folder of the project. The Pulumi stack for each environment has the name of the environment.

- Each `pulumi` command runs without prompts. It gets the environment of the caller without the GitHub token.
- That environment names the backend, with `PULUMI_BACKEND_URL`, such as an S3 bucket for a state that you manage. It also holds the passphrase or the key for secrets.
- Pin `pulumi` in `[tools]` so that each release uses the same version, or put it on the `PATH`.

The two commands do these steps:

- `plan` runs `pulumi install`, `pulumi stack select <environment> --create`, and `pulumi preview --refresh`. It shows one step for each resource that the preview changes. Thus a change made outside Pulumi also shows as a step.
- `apply` runs the same first two commands, then `pulumi up --refresh`.

## The release workflow

`release.yml` runs after each run of the check workflow for a push to the main branch, and on each dispatch. The conclusion of the check run has no effect, because the `checks` gate examines the tasks of each release.

The workflow has two jobs:

1. `pending` runs `urepo ci apply --list`. The command lists each release whose desired commit is not live, whose gates pass, and that no failed attempt holds. It writes each held release to the job summary, with the gate or the failed attempt that holds it.
2. `apply` runs `urepo ci apply <project>@<environment>` for each listed release, in the concurrency group `urepo-<environment>-<project>`. Each run calculates the desired commit, the live commit, and the gates again. When a gate holds the release by then, the run reports it as held, and the job succeeds.

Each `apply` job runs on the `runner` of the release table. It runs in the GitHub environment with the name of the urepo environment, with `deployment: false`. Thus a release to `prod` reads the secrets of the GitHub environment `prod`.

- Put the deployment credentials in these GitHub environments.
- Limit each of these GitHub environments to the main branch. Then a dispatch of a changed workflow on a different branch cannot get the credentials.

Use `urepo release status` to see what holds each release, and `urepo release plan` to see what a release would do. [Commands](../reference/cli.md#release) gives their output.
