# Facts: the working slice

The slice of Phase 0, step 2. It takes project `c` of `examples/acme` from a change to a deploy, as the design's example shows it. The acceptance test `crates/cli/tests/acceptance` runs it with the real `urepo`, a simulated GitHub on a local port, and stand-in programs.

## Contract C1: `crates/api`

The six primitives:

| Type | What it is |
| --- | --- |
| `Project` | A folder that is tested or deployed as one unit: name, path, lang, needs, deploy, tasks, and the keys of the file that this urepo cannot run |
| `Link` | One project needs another, with the file that states it |
| `Task` | A command of a project: run, after, outputs, env, secrets, from, and the unsupported keys |
| `TaskName` | `project:task`, as people type it |
| `Build` | A project at one commit, made ready to run: commit, digest, and the kept files |
| `Environment` | A place where builds run: name, and `auto` |
| `Service` | Something that a project needs on your machine: its name |
| `Tool` | A program at an exact version |
| `Commit` | A git commit, printed with seven digits |

The four extension points, one method for each question:

| Trait | Questions |
| --- | --- |
| `Language` | `name`, `find` (`FindQuestion` to `FindAnswer`), and `tasks` (`TasksQuestion` to `TasksAnswer`) |
| `Deploy` | `name`, `build` (`BuildQuestion` to `BuildAnswer`, with `&dyn Tasks` to run the tasks that a build needs), and `run` (`RunQuestion` to `RunAnswer`) |
| `Forge` | `name`, `checks` (the workflow files), `marks`, `deployments`, `add_deployment`, `set_state`, `request`, and `deploys_here` |
| `Services` | `name` only. `up`, `down`, and `status` come with E9 |

The data of the questions: `FindQuestion`, `FindAnswer`, `Workspace`, `FoundProject`, `FoundLink`, `TasksQuestion`, `TasksAnswer`, `FoundTask`, `ProjectPlace`, `BuildQuestion`, `BuildAnswer`, `RunQuestion`, `RunAnswer`, `ForgeFile`, `Marks`, `Mark`, `Deployment`, `DeployState`, `Request`, and `ExtensionError`.

The JSON of the Language and Deploy questions is in `urepo_api::question`: `Question` (tagged by `ask`), `Asked` and `Answered<T>` (each with `version`), `VERSION = 1`, and `QuestionError`. One golden file holds each question and each answer in `crates/api/tests/golden`.

The seams between the folders of the core:

| Seam | From | To | What it is |
| --- | --- | --- | --- |
| `Config`, `ProjectConfig`, `LanguageConfig`, `TaskConfig` | `config/` | everything | `urepo.toml`, read |
| `Vec<Project>` | `project/` | `task/`, `deploy/` | The projects, joined with the file |
| `Tasks`, `TaskRequest`, `TaskOutcome` | `task/` | `deploy/`, and each `Deploy` | Runs one task with what it waits for, and puts back cached outputs |
| `History`, `Change`, `HistoryError` | `git/` | `deploy/` | The commit of the checkout, the newest commit of `main`, the commits between two commits with their files, and whether a commit is on `main` |
| `Extensions` | `urepo-cli` | the core | The extensions that ship |

## The folders of `crates/core`

| Folder | Holds |
| --- | --- |
| `config/` | `read` and `parse` of `urepo.toml`, and `ConfigError` with one `Problem` for each line, with its fix. `reader.rs` is the old TOML reader with line numbers |
| `git/` | `Repository`: the files of the repository (`git ls-files`), the top folder, and `History` |
| `project/` | `find`: asks each language `find` and `tasks`, joins `needs`, `without`, `lang`, `[lang.<name>.task]`, and `[project.<name>.task]` |
| `task/` | `select` (the words of `urepo run`), `order` (`after`, `^`), `inputs` (the key and the reason), `cache` (`~/.urepo/cache`), and `Runner` (runs tasks as futures polled together, and is `Tasks`) |
| `deploy/` | `Deployer`: `status` (what each environment runs, and how far behind), `deploy` (`p@env` and `all@env`), the two rules, builds and their kept files, and `auto` |
| `hash.rs`, `files.rs`, `path.rs`, `links.rs` | Hashes and canonical JSON, copies between the repository and the cache, paths from the root, and the links between projects |

## What the slice does not do yet

| Folder or package | Not done | Owner |
| --- | --- | --- |
| `config/` | The golden files of C2 for each wrong key. A project's own `urepo.toml` is refused as not built. `urepo check` | K9 |
| `project/` | Keeping an answer until a file of `read` changes. A bad manifest fails the whole run, and does not skip only the projects that need it. `locked` is always `None` | K1 |
| `task/` | The commit to compare with for a pull request or a merge queue. A lockfile change touches every project of the folder. `shards`, `retries`, `services`, `inputs`, `runner`, `--watch`, `--all`, and words after `--` are refused as not built. No stop from the keyboard, no task logs, no trim of the cache, no bucket, no CI cache. One process per workspace | K2, K3, K4 |
| `deploy/` | `--commit`, `--force`, `--approve`, `approve`, and `verify`. Kept files live only in the cache of the machine that built them. `all@env` stops at the first failure. The deploy commands of the file. The refusal of an environment that accepts other branches | K5, K6 |
| `service/`, `tool/`, `extension/` | Nothing yet. `[tools]` is read, and its versions are part of each key. Tasks use the programs of `PATH` | K7, K8, K10 |
| `urepo-lang-python-uv` | Lockfiles, and which groups the `test` task needs | E2 |
| `urepo-lang-js-npm` | pnpm, Yarn, and Bun, and lockfiles | E3 |
| `urepo-deploy-wrangler` | A route with a `*`, which names no one host to wait for, and a Worker with a `main` script | E5 |
| `urepo-forge-github` | The statuses `urepo/<project>`, the `finish` job, approvals, the check of branch rules, pages of more than 100 items, the CI cache of the languages, and a cache that the plan job reads | E7, E8 |
| `urepo-cli` | `up`, `down`, `init`, `install`, and `check`. The JSON of each output is the slice's own | S1 |
| `urepo-deploy-railway`, `urepo-deploy-pulumi`, `urepo-lang-rust-cargo`, `urepo-services-compose` | Empty packages. Steps 3 to 5 of the example deploy `a` and `b` with Railway, so that test is ignored | E1, E4, E6, E9 |

## Design conflicts

1. **The spacing of `urepo list a`** ("Commands", `urepo list`). Every other output has three spaces between columns. In `urepo list a`, the first two columns of the task table have four. The slice uses three, and aligns the first column of the two tables of one output. The golden file `list-a.txt` differs from the design by one space in the `runs` column.
2. **`needs` in the answer to `find`** ("As a program"). The JSON gives `"needs": ["d"]`, but `urepo list a` shows the file of each link. The slice uses `{"name": "d", "from": "a/pyproject.toml"}`. The design's JSON also has no `version`, while the text says that the questions have one. The slice adds `"version": 1` to each question and answer, and the question `find` also carries `folders`.
3. **The word `workspace`.** The brief of the slice bans it, and the design's answer to `find` names `workspaces` and `workspace`. The slice keeps it only where the design's JSON names it, and the policy test `names.rs` allows it.
4. **The files of `acme`** ("An example"). The tree shows no wrangler config, but `wrangler` reads `assets.directory` from it and names the Worker of each environment. The slice adds `c/wrangler.jsonc`, and `.gitignore` for `dist/`. The design does not show `b/pyproject.toml`, `d/pyproject.toml`, `a/app.py`, `b/app.py`, `c/package.json`, or `c/index.html`, so the slice writes them.
5. **When a task waits.** The table of task keys says that `after` is declared. The failure example shows `a:test skipped, d:test failed` with no `after` in the file. The slice gives every task the default `after = ["^<its own name>"]`.
6. **How wrangler is called.** The design says `wrangler deploy --env <environment>`. The facts say `npx --yes wrangler@4.170.0`. The slice runs the `wrangler` that npm installed for the project, with `--assets <kept files>` and `--message "urepo deploys <commit>"`. See "What the real run changed".

## Where the design is silent, and what the slice chose

- `c@qa already runs 3e1f0c2.` when the environment runs that build. The deploy job prints the sentence of the request with `Deployed.` in place of `Requested.`. `--dry-run` prints `c@qa can go from 8d2c7f0 to 3e1f0c2, which dev runs.`, or the rule that holds it, as an error.
- The first environment takes the newest commit of `main` when a commit since the one that it runs changes the project or a project that it needs. The build is made from a checkout of that commit, and its marks are read. Its sentence has no `which <environment> runs`.
- The deploy workflow runs `urepo deploy all@<first environment>` after each check of `main` that passed. The deploy job is the process where `GITHUB_ACTIONS` is `true`, `GITHUB_REF` is `refs/heads/main`, `GITHUB_WORKFLOW_REF` ends with `@refs/heads/main`, and `GITHUB_EVENT_NAME` is an event of the deploy workflow.
- In the table of `urepo deploy`, an environment that runs no build of a project shows `none`, and a failed newer deploy adds `failed` after the commit.
- When several files of a task change, the reason names the first one, in the order of their paths.
- `from` of a task: the language for its default tasks (`python`), the manifest for scripts (`c/package.json`), and `urepo.toml` for a task that the file changes.
- `urepo list` shows the check tasks in the order of `[check]`, then the other tasks by name. `urepo run` shows the tasks that ran, failed, or were skipped in the order of the run, then the cached tasks by name.
- A time is whole seconds, such as `3s`, or `1m4s`.
- The root of a repository is the highest folder with a `urepo.toml`, from the folder of the command up to the top of its git repository.
- The kept files of a build live in `~/.urepo/cache/builds/<digest>`. A deploy on a machine that does not have them fails, and names the fix.
- `urepo` with no command prints the help. `urepo --version` prints `urepo <version>`. An error goes to standard error. A usage error or a file that breaks a rule exits with 2, a failed task or deploy with 1.
- The help of `urepo list` and `urepo deploy` has the shape of the help of `urepo run`.
- uv: a dependency group makes no link. npm: a root `package.json` with `workspaces` is no project.
- A GitHub deployment that GitHub makes `inactive` ran, so it counts for rule 2.
- `[lang.<name>.task]` gives its tasks to every project of that language.

## What the real run changed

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
| The jobs install nothing | `npm run build` needs `node_modules`, and the tests of `design` need Chromium | Each job that runs tasks runs `.urepo/steps.yml` first, as the design says. The jobs install the pinned urepo |
| The deploy job has the secrets of its environment | A job of a GitHub environment gets its secrets only in expressions | The deploy step exports each secret of `toJSON(secrets)`, but `github_token`, to `urepo deploy` alone |

Open questions that the slice resolved:

- **The secrets of a deploy.** Each secret of the job goes to the deploy step, so the deploy command gets them. A task gets none, because a task starts with an empty environment. Repository secrets come too, because GitHub does not tell them apart.
- **How `wrangler` is found.** As above. It is the version that the lockfile of the project pins.
- **How a job installs dependencies.** The steps of `.urepo/steps.yml`. In 2xf that file still belongs to the old urepo, so the slice wrote its two steps (`npm ci` in three folders, and `npx playwright install chromium`) in the input of the generator.
- **Requests from the command line.** `POST /dispatches` with `event_type: urepo-deploy` runs the deploy workflow of `main` (run 47499279171, event `repository_dispatch`). A request now names its commit, and the job runs `urepo deploy <p>@<env> --commit <commit>`, which deploys that commit or refuses.
- **An `auto` environment.** The job of an environment sends a request for the next one. It does not deploy it with its own secrets.
- **One deploy at a time.** The deploy job holds the group `deploy-<environment>`. `urepo deploy` refuses while a deploy of the project to the environment runs.
- **A cache between check runs.** The second run of the check on one commit showed each task `cached` (run 47499048951). The plan job reads no cache, so it starts a job for each project that has a check task, and each job then finds its tasks `cached`.

What the slice did by hand in 2xf, because the old urepo still runs there: the file is `.github/urepo-slice.toml`, and each job copies it to `urepo.toml` and removes the `urepo.toml` files of the old urepo in the project folders. The check starts on `workflow_dispatch`, and its concurrency group has its own name. The jobs build urepo from the branch `redesign`.

## Design needs a decision

- **The name of a project.** Neither a manifest name nor a folder name is unique in 2xf: `2xf` names an npm and a uv project, and `site`, `python`, and `railway` name several folders.
- **A project's own `urepo.toml` while the old urepo runs.** The old per-project files make the new urepo refuse each project. The slice removes them in its jobs.
- **Dependencies of a job.** npm has no `uv run` that installs on use. Each repository now writes `npm ci` in `.urepo/steps.yml`, or a language gives a setup step.
- **The plan and the cache.** The plan job needs the results of the jobs of `main` to start only the jobs with work.
- **A deploy that a job leaves `in_progress`.** urepo refuses every later deploy of that project to that environment until the `finish` job of the design marks it.
