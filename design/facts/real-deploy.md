# Facts: the real deploy of the slice

The working slice of Phase 0 took one real project to `dev`. This file keeps what that run proved about the real GitHub and Cloudflare. [`CONTRACT.md`](../CONTRACT.md) holds what urepo does now.

The slice took `2xf.org` of the private repository 2xf to `dev` on 2026-12-05, with the real GitHub and Cloudflare. Each change below has a test.

| What the slice assumed | What the real world does | What urepo does now |
| --- | --- | --- |
| An npm project has the `name` of its `package.json` | 2xf names `apps/2xf.org` `2xf`, and its packages `@2xf-org/design`. The `@` and `/` of a scope cannot be in `design@qa` or in an artifact name | An npm project has the name of its folder. A link still matches the package name |
| The first environment takes the newest commit that changes the project | A check writes marks only for the commit that it ran on. The newest change to `2xf.org` had no marks, and the deploy job builds `main` | The first environment takes the newest commit of `main`, and the build, the marks, and the record are of that one commit. A checkout of another commit is refused |
| The marks come from a run of `check.yml` for a push | A workflow file can have another name. A run that a person starts on `main` also runs the files of `main` | The marks come from any run on `main` for a `push` or a `workflow_dispatch` of the commit |
| The deploy job is a run of `deploy.yml` | The same | The deploy job is a run on `main` of a workflow file of `main`, for a deploy event |
| Every deployment with the task `urepo:<project>` is a record of urepo | The old urepo writes deployments with the same task and the payload `{"request": null}` | A deployment without `build` in its payload is left out. One with a bad `build` or `keep` is refused |
| `wrangler` is on `PATH` | A runner has no `wrangler`. 2xf pins it as a dev dependency of the site | `run` uses `node_modules/.bin/wrangler` of the project folder or a folder above it, or else `PATH` |
| `run` ends when `wrangler deploy` ends | The design says that `run` waits until the host is healthy | `run` sends `GET https://<host>/` for each route of the environment until a success, for at most 90 seconds |
| The workflows run on `ubuntu-latest` | 2xf runs on `boat-large` | `runner` of `[check]` is read, and every job runs on it |
| The jobs install nothing | `npm run build` needs `node_modules`, and the tests of `design` need Chromium | Each language installs the dependencies of a workspace before its first task. A browser is a task that `test` waits for. The jobs install the pinned urepo |
| The deploy job has the secrets of its environment | A job of a GitHub environment gets its secrets only in expressions | The deploy step exports each secret of `toJSON(secrets)`, but `github_token`, to `urepo deploy` alone |

Open questions that the slice resolved:

- **The secrets of a deploy.** Each secret of the job goes to the deploy step, so the deploy command gets them. A task gets none, because a task starts with an empty environment. Repository secrets come too, because GitHub does not tell them apart.
- **How `wrangler` is found.** As above. It is the version that the lockfile of the project pins.
- **How a job installs dependencies.** The language extension gives the install command of each workspace. Before a task runs, urepo installs the workspace of its project and of each project that it needs.
- **Requests from the command line.** `POST /dispatches` with `event_type: urepo-deploy` runs the deploy workflow of `main` (run 47499279171, event `repository_dispatch`). A request now names its commit, and the job runs `urepo deploy <p>@<env> --commit <commit>`, which deploys that commit or refuses.
- **An `auto` environment.** The deploy workflow has one job for each environment. The job of a later environment with `auto` runs after the job before it, in the same run. Without `auto`, the jobs of `qa` and `prod` are `skipped` in an automatic run, and the run passes (run 47510086110).
- **One deploy at a time.** One deploy of a project to an environment runs at a time, and deploys of different projects run together. The deploy job holds the group `deploy-<project>-<environment>`, and a deploy waits while an older deploy of the project to the environment runs.
- **A cache between check runs.** The second run of the check on one commit showed each task `cached` (run 47499048951). The plan job reads no cache, so it starts a job for each project that has a check task, and each job then finds its tasks `cached`.

## The second run, with the workflows of today

The second run on 2026-12-05 used one deploy job for each environment, the installs of the language extension, and no step file. Each change below has a test.

| What the code assumed | What the real run did | What urepo does now |
| --- | --- | --- |
| A task needs the installed dependencies of its own workspace only | The build of `2xf.org` imports `sites`, and `sites` imports `design` through its own `node_modules`. The build failed while `sites` was not installed | Before a task runs, urepo installs the workspace of its project and of each project that it needs. Test: `a_task_installs_the_dependencies_of_each_project_that_it_needs` |
| A deploy job finds the build of the check | A deploy job starts with an empty `~/.urepo/cache`, so `build` runs again | Each deploy job puts back the task results that the check job of each deployed project saved. Run 47510086110 restored `urepo-Linux-2xf.org-<commit>`. Test: `a_deploy_job_puts_back_the_check_results_of_each_deployed_project` |

What the run proved:

- **Marks.** The check of `1dba297` on `main` passed and wrote `urepo-marks` (run 47509811861). Before it, a deploy of that commit was refused with `no check of 1dba297 on main left marks`.
- **A cache between check runs.** The second check of `1dba297` showed every task `cached` (run 47510188378).
- **A request that is already true.** A request for `2xf.org@dev` at the commit that `dev` runs started a run on `main` that printed `2xf.org@dev already runs 2b03b4e` (run 47510348033).
- **A browser for the tests.** The tests of `design` need Chromium. A task `browser` runs `npx playwright install chromium`, and `test` waits for it.

Not known:

- **A cached setup task.** `browser` is cached, because a check task waits for it, but what it installs is outside the repository. When `test` must run again on a new runner and `browser` is `cached`, the browser is not there.
- **A record of an install that is gone.** urepo keeps the key of each install in `~/.urepo/cache/machine`. When `node_modules` is removed and the manifests did not change, urepo does not install again, and the tasks fail. This happened on a laptop. A runner that keeps its home folder between runs would see it too.

What the slice did by hand in 2xf, because the old urepo still runs there: the file is `.github/urepo-slice.toml`, and each job copies it to `urepo.toml`. The `urepo.toml` files of the old urepo, `.urepo/urepo.toml` too, leave the index and go into `.git/info/exclude`, so they stay on the disk for the docs that link to them. The check starts on `workflow_dispatch`, and its concurrency group has its own name. The jobs build urepo from the branch `redesign`. A change to `.github/urepo-slice.toml` is not a change to `urepo.toml` in the history, so it does not move a project in `dev`.
