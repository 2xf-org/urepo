# Continuous integration

urepo gives GitHub Actions one check workflow that runs only the stale tasks. Each product of the workspace runs in a job of its own. The workflow needs no path filters and no cache steps. This guide tells how to configure the workflows, the remote store, and a compile cache for Rust.

## Generated workflows

`urepo config init` writes two workflows under `.github/workflows/`. Both pass on a new repository with no store, no variables and no secrets: the steps that need them skip, and urepo uses the local store of each machine.

`check.yml` runs on pull requests and on pushes to `main`. It has three jobs:

1. `plan` runs `urepo ci jobs`. This command lists the jobs that have stale tasks.
2. `run` is a matrix over those jobs. Each job runs `urepo ci run <runner> <group>` on its runner. This command runs each stale task of the group on that runner, and the tasks that they wait for. It writes a table of its tasks to the summary page of the job.
3. `result` always runs and fails unless `plan` succeeded and `run` succeeded or was skipped. Make it the one required check of your branch ruleset.

`release.yml` runs after each check of a push to `main`, whatever its conclusion, and on each dispatch. Its `pending` job runs `urepo ci apply --list`, and its `apply` jobs run `urepo ci apply <project>@<environment>`, each in the GitHub environment of its urepo environment. See [Releases](../concepts/releases.md).

Every job reads the version that `[workspace] urepo` pins, and installs that release with its own installer. A new release of urepo does not change a job until you change the pin.

Try the planner locally in `examples/tally`:

```bash
$ urepo ci jobs
runner         group  stale tasks
ubuntu-latest  app    app:build, app:show
ubuntu-latest  docs   docs:build
ubuntu-latest  lib    lib:build, lib:test
ubuntu-latest  tally  tally:lint
```

With `GITHUB_OUTPUT` set, `urepo ci jobs` also appends `jobs=<json>` for the matrix. With `GITHUB_STEP_SUMMARY` set, `urepo ci run` appends its table there. `urepo ci run` checks staleness again before it runs, so work an earlier job finished counts as done.

The `ci` commands do not show in `urepo --help`, since the workflows call them. `urepo ci --help` lists them.

### One job for each product

A group is the first segment of the name of a project, such as `hub` for `hub/api`. With `roots = ["apps", "packages"]`, each folder below `apps` and `packages` is a group. urepo makes one job for each runner label and group that has a stale task:

- A change to one product starts only the job of that product.
- The first check of a workspace spreads its work over many jobs, so each job stays short.
- A job also runs the tasks that its tasks wait for, in other groups too. Two jobs can run the same task. The task has the same key in each job, so the result is the same.

A heavy task can have a job of its own. Set `job` on the task. The group of the task is then `<group>/<job>`, such as `hub/e2e` for `job = "e2e"` on `hub/api:e2e`:

```toml
[task.e2e]
run = "pnpm e2e"
job = "e2e"
```

Each task of the product that sets the same `job` runs in that group. A task that waits for the heavy task runs it again in its own job, unless the store has its result.

Each `run` job can take up to 60 minutes. Change `timeout-minutes` in `check.yml` if one product needs more time.

## The job's log

The log of a job always shows which tasks run. `urepo ci run` writes a line when each task starts, and a line with its state and time when it ends. The output of each task comes after its end line, folded in a group with the name of that line. The table at the end shows each task again, with the last lines of each failed task.

When GitHub cancels a job, or the job reaches its timeout, the runner sends `SIGINT` or `SIGTERM`. urepo then does these steps:

1. It stops the processes of the running tasks.
2. It writes the output that these tasks wrote before they stopped.
3. It names these tasks in its last line, and exits with status 130 or 143.

```text
lib:test  did not finish
error: SIGTERM stopped the run while these tasks were running: lib:test
```

## Which tasks run, and where

Continuous integration runs every task except tasks with `confirm` and local tasks without outputs, such as a dependency install. A local task still runs before the tasks that wait for it. The `ci` column of `urepo task list` shows the same rule for each task: `cached`, `uncached` for a task with `cache = false`, which runs in every check, or `no`.

A local task without outputs that names its own `runner` is a problem for `urepo config check`, since continuous integration never runs it. Set `local = false` on that task. Also set `cache = true` and `outputs` when its outputs are known.

A task runs on its `runner` label; without one, on the root file's `[workspace] runner`, such as a larger runner of the organization; and without that, on `ubuntu-latest`. urepo keys each task for the platform of its runner, so a laptop plans what each runner will find. It reads the platform from labels GitHub hosts:

| Label | Platform |
| --- | --- |
| `ubuntu-*` | `linux-x86_64`, or `linux-aarch64` when the label ends in `-arm` |
| `macos-*` | `macos-aarch64`, or `macos-x86_64` when the label ends in `-intel` |
| `windows-*` | `windows-x86_64`, or `windows-aarch64` when the label ends in `-arm` |

Any other label, such as a self-hosted runner's, needs a platform. Declare it one time in the root file:

```toml
[runner.linux-8cpu]
platform = "linux-x86_64"
```

Each task whose `runner` names that label gets this platform, and `[workspace] runner` can name the label too. A task can also set `platform` beside its `runner`, and that value replaces the platform of the table. When a label has no platform, `urepo ci jobs` names each task on such a label.

A task with `platform = "any"` has one key for every platform, so its label needs no platform. In GitHub Actions, `urepo ci run` refuses a machine whose platform differs from the one its tasks are keyed for, since the planner would never find what it records.

## The store

Set `[store] remote = "s3://bucket"` in `.urepo/urepo.toml`. Each job then reads the store, and only a push to `main` writes to it.

- A push to `main` writes its records under `trusted/`.
- A pull request reads `trusted/` and writes nothing there. Thus the jobs of a pull request share nothing through the bucket.
- A laptop only reads.

The store never makes a run fail:

- When urepo cannot read the bucket, it continues as if the bucket had no record.
- When the bucket refuses a write, or the write fails, urepo keeps the result in the local store. It stops writes to the bucket for the rest of the run, and prints a warning that names the problem.

urepo writes to the bucket only when `GITHUB_EVENT_NAME` is `push` and `GITHUB_REF` is the main branch. The bucket decides what each key can do. Thus give pull requests a key that can only read.

### The GitHub environment main

On `main`, the `plan` and `run` jobs run in the GitHub environment `main`, which has the name of the branch. Do these steps before the first push:

1. Create the GitHub environment `main`.
2. Limit its deployment branches to `main`.
3. Put only the trusted store credentials in it.

GitHub compares that limit with the ref of the run. The ref of a pull request is `refs/pull/<number>/merge`. Thus a pull request that changes the workflow to name `main` gets neither the secrets nor the role of `main`. `urepo config init` tells you to do this step.

Pull request jobs run in no GitHub environment. The environment name is `${{ github.event_name == 'push' && 'main' || '' }}`, which is empty on a pull request.

Without credentials, the step that sets them does not run, and urepo uses only the local store of each machine. `UREPO_STORE_REMOTE=off` makes urepo ignore `[store] remote` for one process.

### With roles

The workflows that `urepo config init` writes get an AWS IAM role through the identity token of GitHub. Define three repository variables:

| Variable | Value |
| --- | --- |
| `UREPO_STORE_REGION` | The region of the bucket |
| `UREPO_STORE_ROLE` | A role that reads the bucket. Trust `repo:<owner>/<repository>:*` |
| `UREPO_STORE_TRUSTED_ROLE` | A role that reads the bucket and writes under `trusted/`. Trust only `repo:<owner>/<repository>:environment:main` |

The store step does not run until you set `UREPO_STORE_REGION`. It also does not run on pull requests from forks and from Dependabot, which get no identity token.

### With static keys

Use static keys for a bucket that takes no IAM role, such as Cloudflare R2. `urepo config init --store-keys` writes workflows whose store step reads keys from secrets. The step sets `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY`, `AWS_REGION`, and `AWS_ENDPOINT_URL` for the steps after it. Define these values:

| Where | Name | Value |
| --- | --- | --- |
| Repository variable | `UREPO_STORE_REGION` | The region of the bucket, `auto` for R2 |
| Repository variable | `UREPO_STORE_ENDPOINT` | The address of the service, such as `https://<account>.r2.cloudflarestorage.com`. Leave it empty for Amazon S3 |
| Repository secrets | `UREPO_STORE_ACCESS_KEY_ID`, `UREPO_STORE_SECRET_ACCESS_KEY` | A key that only reads the bucket |
| Secrets of the GitHub environment `main` | `UREPO_STORE_TRUSTED_ACCESS_KEY_ID`, `UREPO_STORE_TRUSTED_SECRET_ACCESS_KEY` | A key that reads the bucket and writes under `trusted/` |

The store step does not run until you set `UREPO_STORE_REGION`. A pull request from a fork gets no secrets, so it reads the bucket without a key. A private bucket refuses that read, and the tasks then run as if the store had no record.

### The release jobs

The release jobs use the read-only key or role. They read `trusted/` for the `checks` gate. A release command sees the store key in `AWS_ACCESS_KEY_ID`. Thus a deployment to AWS must set its own variables.

### Expire old objects

urepo never deletes records and blobs under `trusted/`. Add one lifecycle rule to the bucket that deletes objects 90 days after they are written. A record whose blob is gone counts as missing. The next push to `main` that runs the task writes both again.

For Amazon S3, do these steps:

1. Save this rule as `lifecycle.json`:

   ```json
   {
     "Rules": [
       {
         "ID": "urepo-expire",
         "Status": "Enabled",
         "Filter": { "Prefix": "" },
         "Expiration": { "Days": 90 }
       }
     ]
   }
   ```

2. Apply the rule:

   ```bash
   aws s3api put-bucket-lifecycle-configuration --bucket <bucket> --lifecycle-configuration file://lifecycle.json
   ```

For Cloudflare R2, add the same rule in the settings of the bucket, under object lifecycle rules: delete objects 90 days after upload.

## A compile cache for Rust

urepo keeps the result of a task, but not the work of the compiler in it. Thus a Rust task that runs again on a new runner compiles each dependency again. sccache keeps each compiled crate in a bucket, and the bucket of the store can hold it under its own prefix.

Start the sccache server in the `run` job after the store step, so that it has the store key. It then writes on a push to `main`, and only reads on a pull request:

```yaml
- if: runner.os == 'Linux' && vars.UREPO_STORE_REGION != ''
  env:
    VERSION: "0.20.1"
    SHA256: c9f6c5a3ae84d9da0956b28c357a365827bda33f3383647fc0b67484c74a5ea9
    SCCACHE_BUCKET: <bucket>
    SCCACHE_S3_KEY_PREFIX: sccache/
    SCCACHE_REGION: ${{ vars.UREPO_STORE_REGION }}
    SCCACHE_ENDPOINT: ${{ vars.UREPO_STORE_ENDPOINT }}
    SCCACHE_S3_RW_MODE: ${{ github.event_name == 'push' && 'READ_WRITE' || 'READ_ONLY' }}
    SCCACHE_IDLE_TIMEOUT: "0"
  run: |
    archive="sccache-v$VERSION-x86_64-unknown-linux-musl"
    curl -fsSL -o "$RUNNER_TEMP/$archive.tar.gz" "https://github.com/mozilla/sccache/releases/download/v$VERSION/$archive.tar.gz"
    echo "$SHA256  $RUNNER_TEMP/$archive.tar.gz" | sha256sum --check --quiet
    tar -xzf "$RUNNER_TEMP/$archive.tar.gz" -C "$RUNNER_TEMP"
    "$RUNNER_TEMP/$archive/sccache" --start-server
    echo "RUSTC_WRAPPER=$RUNNER_TEMP/$archive/sccache" >> "$GITHUB_ENV"
```

The `cargo` tasks give `RUSTC_WRAPPER` to Cargo, so they compile through the server. sccache does not cache what Cargo builds incrementally. Thus also set `CARGO_INCREMENTAL: "0"` in the `env` of the workflow. The tasks give this variable to Cargo too. The sccache objects expire under the same lifecycle rule as the store objects.
