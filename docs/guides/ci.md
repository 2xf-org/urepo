# CI

urepo writes the workflow that checks each pull request and each push to `main`. The check runs only the check tasks that have work for the commit. You do not edit the workflow.

## The check

`urepo init` writes `.github/workflows/check.yml`. It has no path filters. It has three steps:

1. **Plan.** urepo finds the check tasks that have work for this commit.
2. **Run.** One job starts for each project that has work. The projects of one workspace share a job, so their dependencies install and compile one time. Each job skips what is cached.
3. **Result.** One job, `result`, passes only when every job passed. It fails when a task failed, or when a job was cancelled or did not start. Make `result` the only required check of the branch.

The summary of a run shows the same table as `urepo run`. `urepo run --dry-run` shows what the check of your branch will run.

A job starts with the download caches of each language, and with the Rust `target` folder of the last run. It does not keep `node_modules` or `.venv`. urepo installs the dependencies of each workspace before its first task, as it does on your machine.

## Keep the workflows in step with the file

When `urepo.toml` changes in a way that the workflows must follow, `urepo check` fails:

```text
$ urepo check
.github/workflows/deploy.yml is behind urepo.toml
  fix: urepo init
```

`urepo init` writes the workflows again:

```text
$ urepo init
updated .github/workflows/deploy.yml
```

## Split a task over several jobs

`shards` splits a task over this number of jobs:

```toml
[project.a.task.test]
run    = "uv run --locked pytest"
shards = 2
```

urepo gives each job its part in the variable `UREPO_SHARD`, such as `1/2`. The test tasks of each language read it:

| Language | It needs |
| --- | --- |
| Rust | `cargo-nextest` pinned in `[tools]` |
| Python | `pytest-split` in the project |
| JavaScript | A test runner that takes `--shard` |

The summary shows one row for each shard:

```text
$ urepo run test
d:test       ran      4s   prices.py changed
a:test 1/2   ran      5s   app.py changed
a:test 2/2   ran      4s   app.py changed
b:test       ran      8s   needs d
c:test       cached
```

A test task that cannot split fails, and names the fix. It never runs all of its tests in one shard:

```text
$ urepo run a:test
a:test has shards = 2, and pytest-split is not in uv.lock
  fix: uv add --dev pytest-split, or remove shards from [project.a.task.test]
```

## Choose the runner

`runner` in `[check]` sets the runner of every job. `runner` on a task sets the runner of that task. The default runner is `ubuntu-latest`.

```toml
[check]
tasks  = ["build", "test", "lint"]
runner = "ubuntu-latest"

[project.a.task.test]
runner = "ubuntu-24.04-arm"
```

## Marks for the deploys

After the check of a push to `main`, urepo writes one mark. The mark says, for each project, if it passed or failed at that commit. Only a run on `main` can write it. A deploy reads it. See [the two rules](environments.md#the-two-rules).

The summary of the run shows the table of the check for people.

On GitHub, a mark stays for 90 days. To deploy an older commit, run its check again.

## The cache in CI

CI keeps the task results between runs, with no setup. Each job gets the results of the last run of `main` and of its own branch from the cache of GitHub. Only a run on `main` saves them. So the second check of a new repository is already fast.

## Share the cache with a bucket

A bucket shares the task results with every laptop too. It must speak the S3 protocol, as Amazon S3 and Cloudflare R2 do:

```toml
[cache]
bucket   = "s3://acme-cache"
endpoint = "https://acme.r2.cloudflarestorage.com"
```

- The check of a push to `main` writes its results to the bucket. The key of the bucket is a secret of the GitHub environment `main`, which accepts only `main`. `urepo init` lists what to set.
- A pull request reads the results of the last check of `main` from the cache of GitHub, and never gets the key. A laptop reads the bucket with your own key.
- urepo downloads only what it needs. A cached task whose files nothing uses costs no download.
- A cache that does not answer never fails a run:

```text
$ urepo run test
c:test   ran      3s   index.html changed
a:test   cached
b:test   cached
d:test   cached
s3://acme-cache does not answer, so urepo uses only the cache of this machine
```

The bucket also holds the kept files of each build. See [Builds](builds.md).
