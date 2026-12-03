# Continuous integration

urepo replaces hand-maintained path filters and ad-hoc cache steps in GitHub Actions with one check workflow that plans and runs only stale tasks, then posts a single summary comment on the pull request.

## Generated workflows

`urepo config init` creates two starter workflows under `.github/workflows/`:

1. `check.yml` runs on pull requests and pushes to `main`. The `jobs` job runs `./urepo ci jobs` to emit a matrix with one job per top-level project and runner label holding stale work, one job per stale task with `exclusive = true`, which runs alone on a machine of its own, and contract compatibility checks on `main`. Local-only setup tasks with no outputs (such as `js` `install`) do not create standalone jobs; they run automatically as prerequisites inside any job that depends on them. Each matrix job runs `./urepo ci run <job>` on its runner (`ubuntu-latest` by default). A final `result` job always runs `./urepo ci result` to serve as the single required branch check.
2. `release.yml` runs `urepo ci request` on a dispatch (a request or an approval), then `urepo ci apply --list` / `urepo ci apply`, which it also runs on pushes to `main` and a 15-minute schedule. Its `run-name` writes the dispatch's inputs into the run's name, which the reconciler reads back to trust the records the run writes. Every job uses the workflow's own token, with `deployments: write` and `actions: read`; no GitHub App is needed. Each apply job runs on its release table's `runner` and in the GitHub environment named after the urepo environment, which holds that environment's deployment secrets; limit it to the main branch, and leave required reviewers off it, since the `approvals` gate does that. The request job runs in no GitHub environment and gets no deployment secrets. See [Releases and contracts](../concepts/releases.md).

Both call `./urepo`, so every runner executes the exact version pinned in `.urepo/urepo.toml`.

Try the planner locally in `examples/tally`:

```bash
$ urepo ci jobs
job                 runner         stale tasks
app+ubuntu-latest   ubuntu-latest  app:build, app:show
docs+ubuntu-latest  ubuntu-latest  docs:build
lib+ubuntu-latest   ubuntu-latest  lib:build, lib:test
```

Job identifiers take three forms:

| Form | Example | Runs |
| --- | --- | --- |
| `<project>+<runner>` | `hub+linux-8cpu` | The stale tasks of a top-level project and the projects nested in it on that runner |
| `<project>:<task>+<runner>` | `hub:e2e+ubuntu-latest` | One task with `exclusive = true` |
| `<project>:<task>+<runner>+<commit>` | `hub:compat+ubuntu-latest+7c1e0d4a` | A contract's `check` against a peer's live commit |

Each job also runs the stale tasks its tasks wait for. With `GITHUB_OUTPUT` set, `urepo ci jobs` also appends `jobs=<json>` for the matrix. Each `urepo ci run <job>` re-checks staleness before running so work finished by an earlier job is reused immediately.

## Repository variables and store roles

Set `[store] remote = "s3://bucket"` in `.urepo/urepo.toml` and define three GitHub repository variables:

| Variable | Value |
| --- | --- |
| `UREPO_STORE_REGION` | Bucket region |
| `UREPO_STORE_PR_ROLE` | IAM role permitted to write under `pr/` (trust policy scoped to pull requests) |
| `UREPO_STORE_TRUSTED_ROLE` | IAM role permitted to write under `trusted/` (trust policy scoped to `main`) |

Pin third-party actions in `check.yml` (such as `aws-actions/configure-aws-credentials`) to full commit SHAs before enabling the workflow.

urepo reads the prefix a job writes to from the GitHub Actions event that started it, so no workflow sets it:

| Run | Prefix |
| --- | --- |
| `push`, `schedule` or `workflow_dispatch` on the main branch: the `source` of the first environment, or `main` without environments | `trusted` |
| `pull_request` from a branch of the same repository, not opened by Dependabot | `pr/<number>` |
| Any other run, such as a pull request from a fork or Dependabot, or a push to another branch | None: the job reads the store and writes nothing to it |

Outside GitHub Actions (`GITHUB_ACTIONS` is not `true`) urepo writes to no prefix, so a laptop never writes to the remote store. The bucket's policies still decide what each role's credentials may write.

## Static keys instead of roles

A bucket that takes no IAM role, such as Cloudflare R2, is reached with static keys. `urepo config init --store-keys` writes workflows whose jobs read them from secrets and set `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_REGION` and `AWS_ENDPOINT_URL` on each `./urepo` step that reaches the store. Define:

| Where | Name | Value |
| --- | --- | --- |
| Repository variable | `UREPO_STORE_REGION` | Bucket region (`auto` for R2) |
| Repository variable | `UREPO_STORE_ENDPOINT` | The service's address, such as `https://<account>.r2.cloudflarestorage.com`; empty for Amazon S3 |
| Repository secrets | `UREPO_STORE_ACCESS_KEY_ID`, `UREPO_STORE_SECRET_ACCESS_KEY` | The pull request key: reads the bucket and writes under `pr/` |
| Secrets of the GitHub environment `urepo-trusted` | `UREPO_STORE_TRUSTED_ACCESS_KEY_ID`, `UREPO_STORE_TRUSTED_SECRET_ACCESS_KEY` | The trusted key: writes under `trusted` |

The check jobs run in the GitHub environment `urepo-trusted` on `main` and in `urepo-pr`, which holds nothing, on pull requests; both use `deployment: false`. Create both before the first run, since a job that names a missing environment fails; `urepo config init --store-keys` lists them, and `urepo config check` reports either one missing. Limit the deployment branches of `urepo-trusted` to `main`. GitHub matches that rule against the run's ref, and a pull request's run has `refs/pull/<number>/merge`, so a pull request that edits the workflow to name `urepo-trusted` never gets the trusted key. A repository secret, by contrast, reaches any workflow that a pull request from a branch of this repository changes.

That keeps the trusted key from pull requests, not the `trusted` prefix: a role's policy limits it to a prefix, and a static key reaches every prefix its provider lets it reach. Where the provider cannot limit a key to `pr/`, a pull request can write records under `trusted`, which the `checks` gate trusts. To close that, make the pull request key read-only and run pull requests as in [Without a shared store](#without-a-shared-store), with `UREPO_STORE_REMOTE` set to `off` only on pull requests.

The release jobs read `trusted` with the pull request key: the request job for the `checks` gate of the plan it prints, and the apply jobs for every gate. Every command a release runs sees the store's key in `AWS_ACCESS_KEY_ID`, as it sees a role's key in the generated `release.yml`, so a deployment to AWS sets its own variables.

## Pull request summary and canary

`urepo ci result` reads the job plan and per-job summaries written under `v1/ci/<run>/<attempt>/` in the job's prefix (or in `.urepo/local/trail`, see [Without a shared store](#without-a-shared-store)), re-evaluates staleness, and creates or edits one pull request comment. The comment opens with one line counting the tasks that ran and the tasks that were current, lists any failures below it, and folds the task durations and each environment's affected projects into a collapsed section. Any planned job that left no summary counts as failed and exits with status 1.

The comment carries a hidden marker. Each run edits the latest comment with that marker. If the token cannot edit it, for example because someone ran `urepo ci result` with their own token, the run adds a new comment below it. Use the workflow's `GITHUB_TOKEN` with `pull-requests: write` so the comment comes from `github-actions[bot]`.

To catch undeclared task inputs, schedule `urepo ci canary` on `main`, where a scheduled run writes to `trusted`:

```yaml
name: Canary

on:
  schedule:
    - cron: "0 3 * * *"

permissions:
  contents: read
  id-token: write

jobs:
  canary:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7  # pin by commit SHA
      - uses: aws-actions/configure-aws-credentials@v5
        with:
          role-to-assume: ${{ vars.UREPO_STORE_TRUSTED_ROLE }}
          aws-region: ${{ vars.UREPO_STORE_REGION }}
      - run: ./urepo ci canary
```

When a rerun disagrees with its stored record, `urepo ci canary` reports the task, deletes the bad record, and exits with status 1.

## Without a shared store

A workspace with `[store] remote` can still run the check workflow when a run cannot reach the bucket: before the bucket exists, or on pull requests from forks and Dependabot, which get no credentials for it and no prefix to write to. `UREPO_STORE_REMOTE=off` makes that work. It makes urepo ignore `[store] remote` for the process: it neither reads nor writes the bucket, and the local store works as usual. The job's event still names the pull request whose comment `urepo ci result` keeps.

Without a remote store in use, either because of that variable or because `[store]` names no `remote`, the jobs keep their trail in `.urepo/local/trail` under the workspace root, with the same layout as in the bucket: `v1/ci/<run>/<attempt>/jobs.json` for the plan and `v1/ci/<run>/<attempt>/jobs/<job>.json` for each summary. `<job>` is the job identifier percent-encoded (`hub:e2e+ubuntu-latest` becomes `hub%3Ae2e%2Bubuntu-latest`), so the names work on Linux, macOS and Windows and in artifacts. With a remote store in use, a job whose event gives it no prefix is refused, since it would share nothing.

Each job uploads that folder as an artifact, and the `result` job downloads them all into it before `urepo ci result`. Start from the generated `check.yml`, drop the `aws-actions/configure-aws-credentials` steps and the `id-token: write` permissions, and change the rest as below:

```yaml
env:
  # Quoted, since YAML can read a bare off as false.
  UREPO_STORE_REMOTE: 'off'

jobs:
  jobs:
    # runs-on, permissions and outputs as generated.
    steps:
      - uses: actions/checkout@v7  # pin by commit SHA
      - id: urepo
        env:
          GITHUB_TOKEN: ${{ github.token }}
        run: ./urepo ci jobs
      - uses: actions/upload-artifact@v4  # pin by commit SHA
        with:
          name: urepo-trail-jobs
          path: .urepo/local/trail
          include-hidden-files: true

  run:
    # needs, if, strategy and runs-on as generated.
    steps:
      - uses: actions/checkout@v7  # pin by commit SHA
      - run: ./urepo tool install
      - env:
          JOB: ${{ matrix.job.id }}
        run: ./urepo ci run "$JOB"
      # An artifact name takes no `/` or `:`, which a job identifier may hold.
      - id: artifact
        if: always()
        shell: bash
        env:
          JOB: ${{ matrix.job.id }}
        run: |
          name="${JOB//\//%2F}"
          echo "name=urepo-trail-run-${name//:/%3A}" >> "$GITHUB_OUTPUT"
      - uses: actions/upload-artifact@v4  # pin by commit SHA
        if: always()
        with:
          name: ${{ steps.artifact.outputs.name }}
          path: .urepo/local/trail
          include-hidden-files: true

  result:
    # needs, if, runs-on and permissions as generated.
    steps:
      - uses: actions/checkout@v7  # pin by commit SHA
      - uses: actions/download-artifact@v4  # pin by commit SHA
        with:
          pattern: urepo-trail-*
          merge-multiple: true
          path: .urepo/local/trail
      - env:
          GITHUB_TOKEN: ${{ github.token }}
        run: ./urepo ci result
```

The folder starts with `.`, so each upload sets `include-hidden-files`. The upload in `run` has `if: always()`, so a job whose tasks failed still leaves its summary. An empty `UREPO_STORE_REMOTE` leaves the store on, so one workflow can turn the store off only where it has no credentials, for example `UREPO_STORE_REMOTE: ${{ github.event.pull_request.head.repo.fork && 'off' || '' }}`.

Without the store, tasks share nothing: each job builds what its tasks wait for again, and no record reaches `trusted`. A release's `checks` gate reads trusted records, so a workspace that releases needs the store on `main`.
