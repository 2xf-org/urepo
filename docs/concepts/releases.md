# Releases and contracts

A release moves one project in one environment to a target commit. urepo compares the desired commit in git against the latest successful GitHub deployment record and applies the change only when every configured gate passes. Git and GitHub hold all state, so there is no separate deployment server to run.

The runnable example in [`examples/release`](../../examples/release) demonstrates environments, rollout waves, windows, `before`/`finally` tasks, and contracts. Every `urepo release` command reads GitHub and requires `GITHUB_TOKEN` or `GH_TOKEN`.

## Environments and release files

Environments in `.urepo/urepo.toml` form one linear chain. Exactly one environment names its feeding branch in `source`, and every later environment names its predecessor in `after`:

```toml
# .urepo/urepo.toml
[workspace]
name       = "harbor"
urepo      = "202612.3.6"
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

An environment with `auto = true` automatically releases the newest passing commit on `source` that touched the project or its dependencies, with no release file. Every non-automatic environment reads its desired commit from `.urepo/releases/<environment>/<project>.toml` (nested projects nest, such as `.urepo/releases/prod/hub/api.toml`):

```toml
# .urepo/releases/prod/hub.toml
commit       = "7c1e0d4a9b1f"
requested_by = "felipe"
override     = []
reason       = ""
```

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
| `approvals` | The merged release PR has at least `approvals` approving reviews on its final commit from `approvers` (excluding the PR author and final commit author) |
| `contract` | Every bound partner shares the target commit's contract hash or has a trusted compatibility check record |

`approvals`, `approvers`, and `window` are always read from the main branch, never from the PR under review.

A project that takes no part in the preceding environment is held by `after` until its release table says what it follows: `after = "<environment>"` names an earlier environment it does release to, and `after = false` follows none, so the gate is absent, as for a project that releases to `qa` and `prod` but not `dev`. Only a project's release table sets `after = false`.

Request a release with `urepo release request gateway@prod --commit <sha>` (omitting `--commit` uses the commit live in the preceding environment). That dispatches `release.yml`, which runs `urepo ci request` as the urepo GitHub App to open a release PR containing the plan. The request may name any commit of the main branch and runs without deployment credentials, so its plan runs no code of that commit: it lists the commits and the gates, and leaves out `prepare` and each instance's `plan` steps. Run `urepo release plan` where the credentials are to see the steps. Once reviewed and merged, `release.yml` runs `urepo ci apply --list` and `urepo ci apply <project@environment>` on pushes to `main` and every 15 minutes until live.

Each `urepo ci apply` job runs on the release table's `runner` (`ubuntu-latest` by default) inside the GitHub environment named after the urepo environment, so a release to `prod` reads the secrets of the GitHub environment `prod`. Put deployment credentials there. Leave required reviewers off those GitHub environments: the `approvals` gate already decides who approves a release, and a GitHub reviewer would hold the job a second time. The job sets `deployment: false`, so GitHub writes no deployment record beside urepo's `<environment>:<project>` records.

Pass `--override <gate>` (`after`, `window`, or `contract`) with `--reason "<text>"` to waive a gate in the release file; `checks` and `approvals` cannot be waived. Rollbacks are ordinary release requests targeting an earlier commit.

## Contracts

A `[contract.<name>]` binds two or more projects on a set of workspace-root file globs (`paths`). The contract hash of a commit is the BLAKE3 hash of the sorted matching paths and their file hashes at that commit.

If a release does not change contract files, the contract gate passes immediately. If it does change them, the release proceeds alone only when the contract names a `check` task (which must declare `UREPO_PEER_COMMIT` in `pass`) with a `trusted` record matching each live peer commit. Otherwise the release becomes joint: it waits until all bound partners have release files targeting a matching contract hash, then applies them together in one shared concurrency group (`urepo-<environment>-<a>+<b>`).

If a joint release succeeds on one partner and fails on another, `urepo release status` reports the contract disagreement and holds further releases until the failed partner catches up or the succeeded partner rolls back.

## Repository conditions and `urepo config check`

The release protocol relies on three external repository conditions checked by `urepo config check` (add `--strict` to treat unchecked items as failures):

1. Deployment credentials exist only in continuous integration, never on developer laptops. With store keys, the GitHub environments `urepo-trusted`, limited to the main branch, and `urepo-pr` exist.
2. Coding agents use their own GitHub identities and do not appear as human `approvers`.
3. The main branch and `.urepo/` configuration files are protected by rulesets (or branch protection) and `CODEOWNERS`, with the urepo GitHub App installed with pull request, comment, and deployment permissions.

A team that pushes to the main branch and opens pull requests only for releases sets `pushes = true` on the environment with `source`. `urepo config check` then asks for no rule on the branch and notes the cost: whoever can push to it can change the release files and the settings of the gates, `approvals` and `approvers` included, without review.
