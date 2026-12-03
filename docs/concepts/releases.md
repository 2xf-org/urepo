# Releases and contracts

A release moves one project in one environment to a target commit. urepo compares the desired commit, the newest request the release workflow recorded, against the latest successful GitHub deployment record and applies the change only when every configured gate passes. Git and GitHub hold all state, so there is no separate deployment server to run, and the release workflow needs only its own `github.token`.

The runnable example in [`examples/release`](../../examples/release) demonstrates environments, rollout waves, windows, `before`/`finally` tasks, and contracts. Every `urepo release` command reads GitHub and requires `GITHUB_TOKEN` or `GH_TOKEN`.

## Environments and requests

Environments in `.urepo/urepo.toml` form one linear chain. Exactly one environment names its feeding branch in `source`, and every later environment names its predecessor in `after`:

```toml
# .urepo/urepo.toml
[workspace]
name       = "harbor"
urepo      = "202612.3.7"
extensions = ["github"]

[environment.dev]
source = "main"
auto   = true

[environment.qa]
after = "dev"

[environment.prod]
after     = "qa"
approvals = 1
approvers = ["mara"]

[contract.ledger-gateway]
paths = ["messages/**"]
binds = ["ledger", "gateway"]
check = "ledger:compatibility"
```

An environment with `auto = true` automatically releases the newest passing commit on `source` that touched the project or its dependencies. Every other environment releases the newest request for the project there. A request is a dispatch of the release workflow, from `urepo release request` or the Actions tab, whose `request` job records it as a GitHub deployment of the commit under the name `<environment>:<project>`, with the task `urepo:request` and the request as its payload:

```json
{"action": "request", "project": "hub", "with": [], "member": "hub", "environment": "prod",
 "commit": "7c1e0d4a9b1f", "override": [], "reason": null, "actor": "felipe", "run": 4182,
 "request": null}
```

Anyone with write access can create a deployment through GitHub's API, so the reconciler trusts a record only when its run vouches for it:

- the workflow's token created it (`github-actions[bot]`);
- the run is of `release.yml` (or `UREPO_RELEASE_WORKFLOW`), on the main branch, started by `workflow_dispatch` from the account the record names;
- the run's name, which the workflow's `run-name` writes from its inputs, asks for exactly what the record says: `request hub@prod 7c1e0d4a9b1f`, then ` with <partners>` and ` override <gates>` when there are any;
- the record was written while the run ran, so a copy of an old record written later is a replay and does not count.

Of the records that pass, the request whose run started last is the desired one.

## Project release tables, instances, and waves

A project joins an environment by declaring `[release.<environment>]`. Inline commands run via `sh -c` in the workspace root with these placeholders replaced:

| Placeholder | Value |
| --- | --- |
| `{project}`, `{environment}` | The release's project and environment |
| `{instance}` | The instance's name, empty for the unnamed instance |
| `{commit}` | The target commit (`plan` and `apply`) |
| `{from}` | The commit live on the instance before this release, empty when none is (`plan` and `apply`) |
| `{image:NAME}` | The image's digest from the trusted records at the target commit (`apply`) |

Set `use = "<extension>"` to delegate `current`, `plan`, and `apply` to an extension instead: `pulumi`, which is built in, or a local one.

Release commands and extensions see the caller's whole environment, with the tools the lock pins for the project (its `[tools]` over the root's) first on `PATH`, as `urepo tool run` gives them. A tool that `urepo tool install` has not installed stops the release before it creates a deployment record; the release workflow installs tools before `urepo ci apply`.

`plan` and `apply` deploy the target commit's files. When the workspace is checked out at the target commit they run in it; otherwise urepo checks the target commit out beside it, in `.urepo/local/trees/`, runs them there, and removes the tree afterwards, so a clone needs the whole history (`fetch-depth: 0`). `current` runs in the workspace.

`prepare` lists tasks that run in that checkout before `plan` and `apply`, so the commands find what the tasks make, such as a package the project's program loads that has to be installed and built first. The checkout is loaded as its own workspace, so the tasks are the target commit's, and the tasks they wait for run first, as with `urepo run`. A failing task of `prepare` fails the release before `before` or any instance runs, and fails a plan. `urepo ci request` runs neither `prepare` nor `plan`.

```toml
# infra/urepo.toml
[release.prod]
use     = "pulumi"
prepare = ["packages/railway:build"]
```

### Pulumi

`use = "pulumi"` releases the Pulumi project in the project's folder, whose stack for each environment has the environment's name. Every `pulumi` command runs without prompts and with the caller's environment, which names the backend (`PULUMI_BACKEND_URL`, such as an S3 bucket for a self-managed state) and holds the passphrase or key for secrets. Pin `pulumi` in `[tools]` so every release uses the same version, or put it on the `PATH`.

- `current` is the commit the stack's `urepo:commit` tag names, or none when the stack or the tag does not exist.
- `plan` runs `pulumi install`, `pulumi stack select <environment> --create`, and `pulumi preview --refresh`, with one step for each resource the preview changes, so a change made outside Pulumi shows as a step too.
- `apply` runs the same two commands, `pulumi up --refresh`, and then sets the tag to the commit.

```toml
# infra/urepo.toml
[release.dev]
use = "pulumi"
```

Projects with multiple deployment targets set `instances` (a list of names or a relative path to a JSON array) and `rollout` waves (`*` expands to all remaining instances):

```toml
# gateway/urepo.toml
[project]
name    = "gateway"
depends = ["messages"]

[release.prod]
apply     = "sh tools/release/gateway {instance} {commit}"
instances = "instances.json"
rollout   = [["pilot"], ["*"]]
before    = ["ledger:pause-gateways"]
finally   = ["ledger:resume-gateways"]
approvals = 2
approvers = ["mara", "gateway-owners"]
window    = { days = ["sat", "sun"], from = "01:00",
              to = "06:00", zone = "America/New_York" }
```

`before` and `finally` tasks read the release they bracket through `pass`: `UREPO_RELEASE_PROJECT`, `UREPO_RELEASE_ENVIRONMENT`, `UREPO_RELEASE_COMMIT` (the target commit), and `UREPO_RELEASE_FROM`, the commit live on every instance the release moves, empty when none is live or the instances differ. In a joint release, every member's tasks see the values of the release `urepo ci apply` was run for.

Each member's `prepare` runs first, then `before`. Instances run sequentially within each wave. Any failure stops later waves, marks unreached instances failed, and still runs `finally`. Because a killed runner cannot execute `finally`, paused external systems should enforce their own timeout.

## The five gates

Every configured gate must pass before a release applies (`checks` is always active):

| Gate | Passes when |
| --- | --- |
| `checks` | Every cached task of the project and its dependencies has a `trusted` store record at the target commit |
| `after` | The target commit is live on every instance of the preceding environment (for at least `soak`, if set) |
| `window` | Current time falls inside `window` (`days`, `from`, `to`, and IANA `zone`) |
| `approvals` | At least `approvals` people that `approvers` names asked for the newest request or approved it |
| `contract` | Every bound partner shares the target commit's contract hash or has a trusted compatibility check record |

`approvals`, `approvers`, and `window` are always read from the main branch.

A project that takes no part in the preceding environment is held by `after` until its release table says what it follows: `after = "<environment>"` names an earlier environment it does release to, and `after = false` follows none, so the gate is absent, as for a project that releases to `qa` and `prod` but not `dev`. Only a project's release table sets `after = false`.

Request a release with `urepo release request gateway@prod --commit <sha>` (omitting `--commit` uses the commit live in the preceding environment). That dispatches `release.yml`, whose `request` job runs `urepo ci request`: it checks the commit is on the main branch, prints the plan, and records the request. The request may name any commit of the main branch and runs without deployment credentials, so its plan runs no code of that commit: it lists the commits and the gates, and leaves out `prepare` and each instance's `plan` steps. Run `urepo release plan` where the credentials are to see the steps. The same run then runs `urepo ci apply --list` and `urepo ci apply <project@environment>`, as `release.yml` does on pushes to `main` and every 15 minutes until the release is live.

Approve the newest request with `urepo release approve gateway@prod`. It dispatches `release.yml` with the action `approve` and the request's commit; the `request` job refuses an account that `approvers` does not name, and records the approval of that request. A request made by an approver counts as that person's approval, so a team with one approver releases with one dispatch. A newer request replaces the older one, approvals included.

Each `urepo ci apply` job runs on the release table's `runner` (`ubuntu-latest` by default) inside the GitHub environment named after the urepo environment, so a release to `prod` reads the secrets of the GitHub environment `prod`. Put deployment credentials there, and limit each of those GitHub environments to the main branch, so a dispatch of an edited workflow on another branch never reaches them. Leave required reviewers off them: the `approvals` gate already decides who approves a release, and a GitHub reviewer would hold the job a second time. The job sets `deployment: false`, so GitHub writes no deployment record beside urepo's `<environment>:<project>` records.

Pass `--override <gate>` (`after`, `window`, or `contract`) with `--reason "<text>"` to waive a gate in the request; `checks` and `approvals` cannot be waived. Rollbacks are ordinary release requests targeting an earlier commit.

## Contracts

A `[contract.<name>]` binds two or more projects on a set of workspace-root file globs (`paths`). The contract hash of a commit is the BLAKE3 hash of the sorted matching paths and their file hashes at that commit.

If a release does not change contract files, the contract gate passes immediately. If it does change them, the release proceeds alone only when the contract names a `check` task (which must declare `UREPO_PEER_COMMIT` in `pass`) with a `trusted` record matching each live peer commit. Otherwise the release becomes joint: request the partners with it, `urepo release request ledger@prod --with gateway`, and one dispatch records a request for each at the same commit. `urepo ci request` refuses a request that changes a contract and leaves out a partner whose newest request does not match. The reconciler applies the partners together, under the gates of all of them, in one shared concurrency group (`urepo-<environment>-<a>+<b>`).

If a joint release succeeds on one partner and fails on another, `urepo release status` reports the contract disagreement and holds further releases until the failed partner catches up or the succeeded partner rolls back.

## Repository conditions and `urepo config check`

The release protocol relies on three external repository conditions checked by `urepo config check` (add `--strict` to treat unchecked items as failures):

1. Deployment credentials exist only in continuous integration, never on developer laptops. With store keys, the GitHub environments `urepo-trusted`, limited to the main branch, and `urepo-pr` exist.
2. Coding agents use their own GitHub identities and do not appear as human `approvers`.
3. The main branch and `.urepo/` configuration files are protected by rulesets (or branch protection) and `CODEOWNERS`, so no one changes `approvals`, `approvers` or `release.yml` without review.

A team that pushes straight to the main branch sets `pushes = true` on the environment with `source`. `urepo config check` then asks for no rule on the branch and notes the cost: whoever can push to it can change the settings of the gates, `approvals` and `approvers` included, without review.
