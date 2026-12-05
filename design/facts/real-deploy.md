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
- **How a job installs dependencies.** The language extension gives the install command of each workspace, and urepo runs it before the first task of the workspace.
- **Requests from the command line.** `POST /dispatches` with `event_type: urepo-deploy` runs the deploy workflow of `main` (run 47499279171, event `repository_dispatch`). A request now names its commit, and the job runs `urepo deploy <p>@<env> --commit <commit>`, which deploys that commit or refuses.
- **An `auto` environment.** The job of an environment sends a request for the next one. It does not deploy it with its own secrets.
- **One deploy at a time.** One deploy of a project to an environment runs at a time, and deploys of different projects run together. The deploy job holds the group `deploy-<project>-<environment>`, and a deploy waits while an older deploy of the project to the environment runs.
- **A cache between check runs.** The second run of the check on one commit showed each task `cached` (run 47499048951). The plan job reads no cache, so it starts a job for each project that has a check task, and each job then finds its tasks `cached`.

What the slice did by hand in 2xf, because the old urepo still runs there: the file is `.github/urepo-slice.toml`, and each job copies it to `urepo.toml` and removes the `urepo.toml` files of the old urepo in the project folders. The check starts on `workflow_dispatch`, and its concurrency group has its own name. The jobs build urepo from the branch `redesign`.
