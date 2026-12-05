# Environments

An environment is a place where builds run, such as `dev`, `qa`, or `prod`. The first environment takes each merge to `main` by itself. Each later environment takes the build that the environment before it runs, when you request it.

## Name the environments

`environments` names the environments in order:

```toml
environments = ["dev", "qa", "prod"]
```

Each project is deployed by itself. A commit that changes `c` and not `a` checks, builds, and deploys only `c`. To say how a project is built, see [Builds](builds.md).

## See what each environment runs

`urepo deploy` with no project shows the commit that each environment runs:

```text
$ urepo deploy
project   dev       qa                   prod
a         7b9d4a5   7b9d4a5              7b9d4a5
b         a4c2e88   8d2c7f0   2 behind   8d2c7f0   2 behind
c         3e1f0c2   3e1f0c2              3e1f0c2
```

`behind` counts the commits on `main` since the commit that the environment runs. It counts only the commits that change the project, or a project that it needs. A commit that changes only `urepo.toml` counts when the file changes what it says about that project.

An environment that runs no build of a project shows `none`:

```text
$ urepo deploy
project   dev       qa        prod
a         8d2c7f0   8d2c7f0   8d2c7f0
b         8d2c7f0   8d2c7f0   8d2c7f0
c         8d2c7f0   8d2c7f0   8d2c7f0
e         none      none      none
```

## The first environment

`dev` takes the newest commit of `main` when two things are true:

- The check of that commit passed.
- A commit since the one that `dev` runs changes the project, or a project that it needs.

While the check of the newest commit has not passed, `dev` keeps what it runs.

## Request a deploy

To deploy to a later environment, name the project and the environment:

```text
$ urepo deploy c@qa
c@qa goes from 8d2c7f0 to 3e1f0c2, which dev runs. Requested.
```

The Deploy workflow runs the request. After the deploy job of `qa` runs, deploy `c` to `prod`:

```text
$ urepo deploy c@prod
c@prod goes from 8d2c7f0 to 3e1f0c2, which qa runs. Requested.
```

`c@qa` gets the build that `dev` runs. `c@prod` gets the build that `qa` runs. urepo does not make a new build.

On GitHub, the Deploy workflow has a form with two fields, Project and Environment. The form does the same request. `--commit`, `--approve`, and `--force` are on the command line only.

When the environment already runs the build, urepo does nothing:

```text
$ urepo deploy c@qa
c@qa already runs 3e1f0c2, which dev runs.
```

`--dry-run` shows what a deploy would do, with what the deploy extension says that it would change:

```text
$ urepo deploy c@qa --dry-run
c@qa can go from 8d2c7f0 to 3e1f0c2, which dev runs.
  wrangler would send <p>new</p>
  --dry-run: exiting now.
```

## Deploy every project that is behind

`all` deploys each project that is behind in an environment:

```text
$ urepo deploy all@qa
c@qa goes from 8d2c7f0 to 3e1f0c2, which dev runs. Requested.
```

A project goes after the projects that it needs. When one deploy fails, the projects that need it wait, and the others continue. urepo shows what it did, and then exits with the failure.

## Deploy a later environment by itself

`auto = true` sends each build to an environment when the environment before runs it, and its `verify` passed:

```toml
[environment.qa]
auto = true
```

## Approve a deploy

`approve` names the people who can approve a deploy to an environment:

```toml
[environment.prod]
approve = ["mara"]
```

A request from one of these people needs nothing more. A request from another person waits:

```text
$ urepo deploy c@prod
c@prod goes from 8d2c7f0 to 3e1f0c2, which qa runs. Waiting for approval from mara.

$ urepo deploy
project   dev       qa        prod
a         8d2c7f0   8d2c7f0   8d2c7f0
b         8d2c7f0   8d2c7f0   8d2c7f0
c         3e1f0c2   3e1f0c2   8d2c7f0   waiting for approval
```

A named person approves it with `--approve`:

```text
$ urepo deploy c@prod --approve
c@prod goes from 8d2c7f0 to 3e1f0c2, which qa runs. Approved by mara.
```

urepo refuses an approval from another person:

```text
$ urepo deploy c@prod --approve
ann cannot approve a deploy to prod
  fix: ask mara to run urepo deploy c@prod --approve
```

## Rollback

A rollback is a deploy of an older commit. Give the commit with `--commit`:

```text
$ urepo deploy c@prod --commit 8d2c7f0
c@prod goes from 3e1f0c2 to 8d2c7f0, which qa ran. Requested.
```

urepo keeps the build before the one that runs, so only `run` happens. urepo makes an older build again from its commit. A rollback does not undo a database migration.

## The two rules

urepo deploys a commit to an environment only when both rules are true:

1. The check of that commit passed, for the project and for each project that it needs.
2. The environment before runs that commit, or ran it at some time.

When a rule is false, urepo refuses the deploy, and names the fix:

```text
$ urepo deploy all@dev
c@dev cannot take 3e1f0c2: the check of c failed at 3e1f0c2
  fix: correct c, and merge the fix
```

```text
$ urepo deploy c@prod --commit 3e1f0c2
c@prod cannot take 3e1f0c2: qa never ran it
  fix: urepo deploy c@qa, or urepo deploy c@prod --commit 3e1f0c2 --force "the reason"
```

A build whose `verify` failed in an environment does not count as running there:

```text
$ urepo deploy c@prod --commit 3e1f0c2
c@prod cannot take 3e1f0c2: its verify failed in qa
  fix: correct c, and merge the fix
```

`--dry-run` shows the rule that holds a deploy:

```text
$ urepo deploy c@prod --commit 3e1f0c2 --dry-run
c@prod cannot take 3e1f0c2: qa never ran it
  fix: urepo deploy c@qa, or urepo deploy c@prod --commit 3e1f0c2 --force "the reason"
```

## Force a hotfix

`--force` skips the second rule. Give the reason. urepo records who forced the deploy, and the reason:

```text
$ urepo deploy c@prod --commit 3e1f0c2 --force "hotfix for the login page"
c@prod goes from 8d2c7f0 to 3e1f0c2, which qa never ran. Forced by mara: hotfix for the login page. Requested.
```

`--force` does not skip the first rule. The check of the commit must pass.

## When a deploy fails

When `run` fails, urepo shows its output:

```text
$ urepo deploy c@qa --commit 3e1f0c2
c@qa goes from 8d2c7f0 to 3e1f0c2, which dev runs. Failed.

c@qa failed:
  [ERROR] A request to the Cloudflare API (/accounts/acme/workers/scripts/c) failed. Authentication error [code: 10000]
  fix: correct what the output names, then urepo deploy c@qa --commit 3e1f0c2
```

A command can stop halfway, so urepo does not claim to know what the environment runs. `urepo deploy` shows `failed` beside the last commit that was live. A new request tries again.

```text
$ urepo deploy
project   dev       qa                 prod
a         8d2c7f0   8d2c7f0            8d2c7f0
b         8d2c7f0   8d2c7f0            8d2c7f0
c         3e1f0c2   8d2c7f0   failed   8d2c7f0   1 behind
```

Deploys to one environment take turns in one queue of the forge. urepo never stops a deploy halfway, because a deploy can hold a database migration. A deploy that hangs ends as `failed` at the time limit of its job, and it blocks no deploy after it.

## Only main deploys

The Deploy workflow runs only from `main`, and reads `urepo.toml` from `main`. So a branch cannot deploy itself, and cannot change who approves.

This is true only when GitHub refuses other branches. When the file names a deploy, `urepo init` writes the Deploy workflow and names the two rules to set:

```text
$ urepo init
updated .github/workflows/check.yml
wrote .github/workflows/deploy.yml

Only main deploys when GitHub holds these rules:
  dev, qa, and prod accept only main                               Settings, Environments, Deployment branches
  main is protected, with a review and the check result required   Settings, Branches
  no one can make a tag named main                                 Settings, Rules, Rulesets
```

urepo refuses to request a deploy to an environment that accepts other branches:

```text
$ urepo deploy c@qa
qa accepts deploys from every branch
  fix: on GitHub, let qa accept only main, in Settings, Environments, qa, Deployment branches
```

The Deploy workflow refuses a run from a branch other than `main`:

```text
$ urepo deploy c@qa --commit 3e1f0c2
c@qa cannot take 3e1f0c2 from the branch feature: only main deploys
  fix: merge feature into main, and run urepo deploy c@qa
```

## Where urepo keeps the deploys

GitHub holds them, so there is no server to operate:

- Each deploy is a GitHub deployment.
- Each request is a run of the Deploy workflow.
- A request that waits for approval is a queued deployment.
- The secrets of an environment live in the GitHub environment of the same name. Only the deploy commands of that environment get them. A task never gets them.

On your machine, `urepo deploy` uses the login of `gh`.
