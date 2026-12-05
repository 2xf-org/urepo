# Facts: urepo-forge-github

Read on 2026-12-05. Sources are docs.github.com unless named. `gh api` calls were read-only (GET).
2xf, the first repository on urepo, is private and on GitHub's Team plan. Both facts change several answers below.

Every scheme below trusts "a run on `main`". That trust holds only when `main` takes changes only
through pull requests, and each environment accepts only `main`. So `urepo deploy` checks both before it
requests a deploy (Answer 5).

## Answer 1: commit marks

- **Statuses.** "Users with push access in a repository can create commit statuses for a given SHA"; "a limit of 1000 statuses per sha and context" (rest/commits/statuses). No limit on distinct contexts is documented. The combined status (`GET /commits/{ref}/status`) gives the newest status per context and pages with `per_page` (max 100). GraphQL `statusCheckRollup` also reads them in one query.
- **Check runs.** "Write permission for the REST API to interact with checks is only available to GitHub Apps"; at most 1000 check runs with one name in a suite (rest/checks/runs). `GITHUB_TOKEN` is an app token with `checks: write`, so a workflow can create them. Which suite an API-created run lands in is not documented (see Not known).
- **Statuses can be forged from a branch.** A workflow file on a branch is the branch's own version. It can set `permissions: statuses: write` and post `urepo/a = success` on any sha, including a `main` commit. The creator is then `github-actions[bot]`, the same as a real mark. It can also copy a real `target_url`. Checking "the commit is on main AND the creator is github-actions[bot] AND the target_url is a main run" is not enough: the run is real, but the mark is not.
- **What a branch cannot write:** a workflow run with `event=push, head_branch=main` (only a push to `main` makes one), and the artifacts of that run. An artifact upload uses that run's own runtime token, and there is no REST endpoint that uploads artifacts.
- **Recommendation.** On a push to `main`, the `result` job uploads one artifact, `urepo-marks` (`{"a":"passed","b":"failed",...}`, every project). It also posts statuses `urepo/<project>` so people can see them on the commit page. urepo never trusts those statuses. A reader takes `GET /actions/workflows/check.yml/runs?head_sha=X&branch=main&event=push`, keeps the newest completed run (also checks `path == .github/workflows/check.yml`), then reads `GET /actions/runs/{id}/artifacts` and downloads `urepo-marks`. That is three calls, from a job or from a laptop.
- **Limit.** Artifacts expire. 2xf: `GET /actions/permissions/artifact-and-log-retention` -> `{"days":90,"maximum_allowed_days":90}`. The automatic deploy to `dev` reads the marks minutes later. A later deploy of a commit whose marks expired needs its check to run again on `main`, as the design says.
- **Today.** `core/src/ci/trusted_records.rs` recomputes each task key in the commit's tree and looks it up under `trusted` in the S3 store. Only the GitHub environment `main` (branch policy `main`) holds the write key. That cannot be forged, but it needs a bucket and two key pairs. The design makes the bucket optional, so the trust has to come from the forge.

## Answer 2: the Actions cache between jobs

- **Limits** (actions/reference/workflows-and-actions/dependency-caching): 10 GB per repository by default ("can be increased by ... repository administrators"). Entries that nobody reads for 7 days are removed. When the cache is full, the entries read longest ago go first. "Workflow runs can restore caches created in either the current branch or the default branch." A run cannot restore caches of child or sibling branches. A `pull_request` cache "can only be restored by re-runs of the pull request". "You cannot change the contents of an existing cache." 200 uploads and 1500 downloads per minute per repository.
- **Direct API.** The cache service v2 is an internal Twirp API (`twirp/github.actions.results.api.v1.CacheService` at `ACTIONS_RESULTS_URL`, with `ACTIONS_RUNTIME_TOKEN`). No docs.github.com page documents it. sccache, BuildKit and OpenDAL (Rust, `services/ghac`) use it. The two variables reach only actions, not `run:` steps. sccache's GHA.md exports them with `actions/github-script`. The v1 protocol was turned off on 2025-04-15 (BuildKit docs), so the internal API has already changed once.
- **Today.** urepo does not use the Actions cache. `check.yml` reads an S3 store (`UREPO_STORE_*`) and runs sccache on S3. The two Actions caches in 2xf come from `setup-node` and mise (`GET /actions/caches`, 183 MB).
- **Recommendation.** Use `actions/cache/restore` and `actions/cache/save` once per job around `~/.urepo/cache`. Use key `urepo-<os>-<job>-<sha>` and restore key `urepo-<os>-<job>-`. Save only when `github.ref == 'refs/heads/main'` and a task ran. A pull request then reads `main`'s newest entry and writes nothing. This is documented and stable, uses one upload per job, and never comes near 200 per minute. The cost is that a job downloads its whole folder, so "downloads only what is needed" holds only for the bucket.

## Answer 3: dependency folders

Use the same mechanism, with a separate entry per job keyed on the lock file hash (`urepo-deps-<os>-<job>-<hash(lock)>`). It is written rarely and restored by prefix. Swatinem/rust-cache caches `~/.cargo` and `./target` (build artifacts of dependencies) only. It leaves out workspace crates, incremental artifacts, and files older than a week, and shows `save-if: ${{ github.ref == 'refs/heads/master' }}`. A full Rust `target` of several GB in each of four workspaces can use up 10 GB and evict the result cache. So: keep only dependencies, keep `CARGO_PROFILE_*_DEBUG=0` and `CARGO_INCREMENTAL=0` as today, and save only on `main`. sccache's GHA backend stores one entry per object, which can exceed 200 uploads per minute ("the storage might not be performed"). Keep it on the bucket (as 2xf does today), not on the GHA cache.

## Answer 4: an approval with no server

- (a) Required reviewers: "required reviewers are only available for public repositories" on Free, Pro, and Team (deployments-and-environments). 2xf is private and on Team, so this is out.
- (c) Custom protection rules need a GitHub App, are public-repo-only below Enterprise, and do not work with `deployment: false`. This is out.
- (b) **Recommendation.** The pending request is a GitHub deployment. The Deploy run of a non-approver checks the rules and creates a deployment (`environment: prod`, `sha: <commit>`, `task: urepo:a`, `payload: {requested_by, run_id}`, `auto_merge: false`, `required_contexts: []`) with status `queued`, then ends with success and the summary "waits for approval". Leave out `required_contexts: []` and GitHub checks every status context and answers 409 (rest/deployments/deployments). `urepo deploy a@prod --approve` sends a request with `approve: true` (see "Requests from the command line"). That run takes the newest `queued` deployment of `a@prod`, checks the rules again, and deploys that commit. The status view lists the newest deployment per project and environment, and shows `queued` as `waiting for approval`.
- **Actor.** `github.actor` is "the user that triggered the initial workflow run"; `github.triggering_actor` is "the user that initiated the workflow run" and differs on a re-run (contexts). A re-run of mara's run by bob has `actor=mara`. Require that both values are in `approve`.

## Answer 5: refusing a request from a branch

- "The deployment branch or tag rule is matched against the `GITHUB_REF` of the workflow run." Protection rules must pass "before a job referencing the environment can proceed", and secrets are given only after that. On private repos, deployment branches are available "for users on GitHub Pro or GitHub Team plans" (deployments-and-environments). Proof: 2xf's `main` environment already has one (`GET /environments/main/deployment-branch-policies` -> `{"name":"main","type":"branch"}`).
- A job on a branch that names `environment: prod` fails before it starts and gets no `prod` secret. Add `if: github.ref == 'refs/heads/main'` on every Deploy job as a second guard. The policy is what protects the secrets, because a branch can edit its own copy of the `if`.
- urepo can read the policy with `GET /repos/{o}/{r}/environments/{env}`. It needs `deployment_branch_policy == {"protected_branches":false,"custom_branch_policies":true}`, and `GET .../environments/{env}/deployment-branch-policies` must list exactly `main` with type `branch`.
- Also check that `main` is protected: `GET /repos/{o}/{r}/rules/branches/main` must return a `pull_request` rule and a `required_status_checks` rule on `result`.

## Answer 6: serialising deploys

The old limit is gone. The concurrency `queue` property takes `single` (the default, one pending run) or `max`: "Up to 100 jobs or workflow runs can be `pending` in the concurrency group". "The combination of `queue: max` and `cancel-in-progress: true` is not allowed" (workflow-syntax). Use a job-level `concurrency: {group: deploy-<project>-<env>, cancel-in-progress: false, queue: max}`. Two requests then run one after the other. Each run checks its rules again when it starts. The second request of the same commit sees that the commit is already live and does nothing.

What the documentation promises, and what urepo writes. In one concurrency group, "only a single job or workflow using the same concurrency group will run at a time", and with `queue: max` "up to 100 jobs or workflow runs can be `pending`" and none of them is cancelled while `cancel-in-progress` is `false` (workflow-syntax, `jobs.<job_id>.concurrency`). "Concurrency group names must be unique across workflows", so a group that another workflow can name is shared with it. urepo writes one group for each environment, `${{ github.workflow_ref }}-<environment>`: the reference of the deploy workflow of `main` is part of the name, so a run of another file, branch, or tag waits in another group and cannot hold or fill the queue of `main`. The unit test of the deploy workflow holds this key on the parsed YAML. Not verified on a real run: that the pending jobs of a group start in the order in which they queued, and that the core of urepo is then right to wait for no older deploy.

## Answer 7: a `result` that fails closed

`needs.<job>.result` is `success`, `failure`, `cancelled`, or `skipped` (contexts). A matrix built from `fromJSON('[]')` fails when the workflow is evaluated. So the run job needs `if: needs.plan.outputs.jobs != '[]'`, which makes it `skipped`. Then `skipped` is right only when the plan said there is no work:

```yaml
result:
  needs: [plan, run]
  if: always()
  steps:
    - env: { PLAN: "${{ needs.plan.result }}", RUN: "${{ needs.run.result }}", JOBS: "${{ needs.plan.outputs.jobs }}" }
      run: '[ "$PLAN" = success ] && { [ "$RUN" = success ] || { [ "$RUN" = skipped ] && [ "$JOBS" = "[]" ]; }; }'
```

A cancelled run, or a run job that never started, is not `success`, so `result` fails. Today's check.yml accepts `skipped` without checking `JOBS`. That is safe only while `plan` succeeding means its output is set. Checking it costs nothing. When the whole workflow is cancelled, `result` does not run or reports `cancelled`, and a required check that is missing or cancelled blocks the merge.

## Answer 8: forks

"Secrets are not passed to the runner when a workflow is triggered from a forked repository", and "The `GITHUB_TOKEN` has read-only permissions in pull requests from forked repositories" (events-that-trigger-workflows). `pull_request_target` "may lead to ... cache poisoning and granting unintended access to write privileges or secrets", so the generated workflows must never use it, and `urepo check` should refuse it in any workflow. A fork PR still saves caches, but only in its own merge-ref scope, which `main` never reads. 2xf has `allow_forking: false`.

## Answer 9: time limits

`timeout-minutes` is "the maximum number of minutes to let a job run before GitHub automatically cancels it. Default: 360". The urepo deployment is written by urepo (`deployment: false`), so GitHub does not change its status. A killed job leaves it `in_progress`. Recommendation: the deploy job saves the deployment id as soon as it creates it. A small job `finish` (`needs: deploy`, `if: always()`, 5 minutes) sets `failure` when `needs.deploy.result != 'success'` and the newest status is still `in_progress`. This handles a time-out, a cancel, and a lost runner. As a backstop, every Deploy run and `urepo deploy` treat an `in_progress` deployment whose `payload.run_id` run is `completed` as `failed`, and the Deploy run writes `failure` for it. Statuses allowed: `error, failure, inactive, in_progress, queued, pending, success` (rest/deployments/statuses).

## Answer 10: the `gh` login on a laptop

A workflow dispatch needs a classic token with `repo` (rest/actions/workflows). Deployment statuses need `repo_deployment`, and commit statuses `repo:status`. Both are inside `repo`, and a private repository needs `repo` anyway. The `workflow` scope is only for changing workflow files. `gh auth login` asks for `repo` by default. Here `gh auth status` shows `repo, workflow, ...`. Today urepo reads only `GITHUB_TOKEN` or `GH_TOKEN` (`ext/src/github/settings.rs`, `TOKEN_VARIABLES`), and otherwise fails with "no token: set GITHUB_TOKEN or GH_TOKEN". It never calls `gh auth token`. The design needs a fallback that runs `gh auth token` and never prints the result.

## What the extension does

```yaml
# check.yml: on pull_request and push to main; concurrency cancels PR runs only
jobs:
  plan:   { permissions: {contents: read}, outputs: {jobs: ...} }   # urepo ci plan
  run:    { needs: plan, if: "needs.plan.outputs.jobs != '[]'", strategy: {fail-fast: false, matrix: {include: "${{ fromJSON(needs.plan.outputs.jobs) }}"}},
            timeout-minutes: 60, permissions: {contents: read},
            steps: [checkout, install urepo, cache/restore deps+results, .urepo/steps.yml, urepo ci run, cache/save (main only)] }
  result: { needs: [plan, run], if: always(), permissions: {contents: read, actions: read, statuses: write},
            steps: [fail-closed test (Answer 7); on push to main: upload-artifact urepo-marks (retention max), post statuses urepo/<p>] }
# deploy.yml: on workflow_dispatch {project, environment}, repository_dispatch [urepo-deploy], and workflow_run [Check] on main
jobs:
  plan:   { if: "github.ref == 'refs/heads/main'", permissions: {contents: read, actions: read, deployments: write} }  # rules, queue or list
  deploy: { needs: plan, environment: {name: "${{ matrix.env }}", deployment: false}, timeout-minutes: <per env>,
            concurrency: {group: "deploy-${{ matrix.project }}-${{ matrix.env }}", cancel-in-progress: false, queue: max} }
  finish: { needs: deploy, if: always(), timeout-minutes: 5, permissions: {deployments: write} }
```

- **mark**: `result`, only on a push to `main`, uploads `urepo-marks` and posts `urepo/<p>` statuses (display only).
- **read a mark**: find the check.yml run with `head_sha=X`, `branch=main`, `event=push`, then its `urepo-marks` artifact.
- **record**: the deploy job creates the deployment (`sha=commit`, `task=urepo:<p>`, `payload.run_id`), then `in_progress`, then `success` or `failure`. `finish` closes jobs that died.
- **request**: the form of the Deploy workflow takes Project and Environment. `urepo deploy a@qa` sends a `repository_dispatch` event (see "Requests from the command line").
- **approve**: the deployment waits as `queued`. An approver's request with `approve` deploys it once both actors are in `approve`. GitHub's required reviewers are not used.

## Requests from the command line

To verify in the slice.

The form of the Deploy workflow has two fields, Project and Environment. `--commit`, `--approve`, and `--force` exist only on the command line. So `urepo deploy` does not use the form. It sends a `repository_dispatch` event (`POST /repos/{o}/{r}/dispatches`, `event_type: urepo-deploy`) with a `client_payload` that holds the project, the environment, the commit, the approve flag, and the reason of `--force`. This event always runs the workflow file of the default branch, so a branch cannot choose the workflow that runs. The token needs `repo`, as in Answer 10.

## Not applied

- Optional form fields Commit, Approve, and Reason. The form has only Project and Environment, and the command line sends the rest.
- `urepo check` verifies the branch rules of the forge. `urepo check` reads only the repository. `urepo deploy` refuses an environment that accepts other branches, and `urepo init` says how to set the rules.
- `urepo check` refuses `pull_request_target` in any workflow (Answer 8).
- A rule in the design: "A deploy that does not end before its time limit is marked `failed`, by the same run or by the next one." The mechanism is in Answer 9.

## Not known

- Which check suite a check run created by `GITHUB_TOKEN` through the API joins, and so whether job check runs could serve as marks.
- Whether `GET /actions/runs/{id}/jobs` still answers after the logs are deleted (retention 90 days).
- Whether a REST-created deployment to `prod` is held by the environment's branch policy. The docs do not say. A branch can probably create a `success` deployment with `GITHUB_TOKEN` and forge "qa ran X". Rule 1 and the approval still hold, but a reader should trust a deployment only when `payload.run_id` is a deploy.yml run on `main`. Testing this needs a write.
- Whether a step with `if: always()` inside a timed-out job runs. The separate `finish` job avoids the question.
- Whether `queue: max` is in GitHub Enterprise Server. Only github.com docs were read.
