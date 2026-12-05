# Facts: the working slice

The slice of Phase 0, step 2. It takes project `c` of `examples/acme` from a change to a deploy, as the design's example shows it. The acceptance test `crates/cli/tests/acceptance` runs it with the real `urepo`, a simulated GitHub on a local port, and stand-in programs.

## Contract C1: `crates/api`

The six primitives:

| Type | What it is |
| --- | --- |
| `Project` | A folder that is tested or deployed as one unit: name, path, lang, its workspace, what stands for its locked packages, needs, deploy, tasks, and the keys of the file that this urepo cannot run |
| `Link` | One project needs another, with the file that states it |
| `Task` | A command of a project: run, after, outputs, env, secrets, from, and the unsupported keys |
| `TaskName` | `project:task`, as people type it |
| `Build` | A project at one commit, made ready to run: project, commit, digest, the kept files, and the image |
| `Environment` | A place where builds run: name, and `auto` |
| `Service` | Something that a project needs on your machine: its name |
| `Tool` | A program at an exact version |
| `Commit` | A git commit, printed with seven digits |

The extension points, one method for each question of the design:

| Trait | Questions |
| --- | --- |
| `Language` | `name`, `find` (`FindQuestion` to `FindAnswer`), and `tasks` (`TasksQuestion` to `TasksAnswer`) |
| `Deploy` | `name`, `build` (`BuildQuestion` to `BuildAnswer`, with `&dyn Tasks` to run the tasks that a build needs), `run` (`RunQuestion` to `RunAnswer`), and `verify` (`RunQuestion` to `RunAnswer`, which passes when an extension has no check of its own). Each question has `{context}` |
| `Forge` | `name`, `checks` (the workflows, which also keep task results between runs), `marks`, `record` (the deploys of a project to an environment, newest first), `add_record`, `set_state`, `request`, and `deploys_here` |

The Services point comes with E9. No placeholder is in the contract.

The data of the questions: `FindQuestion`, `FindAnswer`, `Workspace` (path, root files, lockfile, stub manifests, folders to keep, and the install command), `FoundProject` (path, workspace, needs, and locked), `FoundLink` (`{path, from}`), `TasksQuestion`, `TasksAnswer`, `FoundTask` (name, run, after, outputs, and from), `ProjectPlace`, `BuildQuestion`, `BuildAnswer` (kept files, or an image with its digest), `RunQuestion`, `RunAnswer`, `ForgeFile`, `Marks`, `Mark`, `Deployment` (an id, the environment, a `Build`, and a `DeployState`), `DeployState`, `Request` (with its commit), and `ExtensionError`. `urepo_api::path` holds the paths from the root of a repository that the core and the extensions share, and `FILE` is `urepo.toml`.

The JSON of the Language and Deploy questions is in `urepo_api::question`: `Question` (tagged by `ask`: `find`, `tasks`, `build`, `run`, and `verify`), `Asked` and `Answered<T>` (each with `version`), `VERSION = 1`, and `QuestionError`. An answer of each version from 1 up to `VERSION` is read. One golden file holds each question and each answer in `crates/api/tests/golden`.

The seams between the folders of the core:

| Seam | From | To | What it is |
| --- | --- | --- | --- |
| `Config`, `ProjectConfig`, `LanguageConfig`, `TaskConfig` | `config/` | everything | `urepo.toml`, read |
| `Vec<Project>` | `project/` | `task/`, `deploy/` | The projects, joined with the file |
| `Tasks`, `TaskOutcome`, `TasksError` | `task/` | `deploy/`, and each `Deploy` | Runs one task with what it waits for, and puts back cached outputs |
| `History`, `Change`, `HistoryError` | `git/` | `deploy/` | The commit of the checkout, the newest commit of `main`, the commits between two commits with their files, and whether a commit is on `main` |
| `Extensions` | `urepo-cli` | the core | The extensions that ship |

The policy test `folders.rs` holds the seams: a folder of the core uses only itself and the modules at the top of `crates/core/src`.

## The folders of `crates/core`

| Folder | Holds |
| --- | --- |
| `config/` | `read` and `parse` of `urepo.toml`, `check_files` (no `urepo.toml` below the root), and `ConfigError` with one `Problem` for each line, with its fix. `reader.rs` is the old TOML reader with line numbers |
| `git/` | `Repository`: the files of the repository (`git ls-files`), the top folder, and `History` |
| `project/` | `find`: asks each language `find` and `tasks`, names each project by its folder, and joins `needs`, `without`, `lang`, `[lang.<name>.task]`, and `[project.<name>.task]` |
| `task/` | `select` (the words of `urepo run`), `order` (`after`, `^`), `inputs` (the key and the reason), `cache` (`~/.urepo/cache`, with `machine/` for what stays on one machine), and `Runner` (what is cached, the install of each workspace, and the run as futures polled together; it is `Tasks`) |
| `deploy/` | `Deployer`: `status` (what each environment runs, and how far behind), `deploy` (`p@env` and `all@env`), the two rules, builds and their kept files, one deploy of a project to an environment at a time, `verify`, and `auto` |
| `hash.rs`, `files.rs`, `links.rs`, `words.rs` | Hashes and canonical JSON, copies between the repository and the cache, the links between projects, and the nearest spelling of a word |

## What a task reads

The key of a task holds its command and its keys `after`, `outputs`, `env`, and `secrets`; the content and the executable bit of each file of its project (a symbolic link is its target, never followed); the root files of its workspace, with the lockfile replaced by `locked` when the language gives it; one hash for each project that it needs, of that project and of what it needs in turn; the key of each task that it waits for; the variables of `[env]`, of `env`, and `PATH`; the operating system and the processor; and, for each pinned tool, the program that `PATH` gives after its symbolic links. Until K7 puts the pinned tools on the `PATH` of a task, the key holds the program that the task really runs, and not the pinned version, and the reason says `node changed`.

## What the slice does not do yet

| Folder or package | Not done | Owner |
| --- | --- | --- |
| `config/` | The golden files of C2 for each wrong key. `urepo check` | K9 |
| `project/` | Keeping an answer until a file of `read` changes. A bad manifest fails the whole run, and does not skip only the projects that need it | K1 |
| `task/` | The commit to compare with for a pull request or a merge queue. `shards`, `retries`, `services`, `inputs`, `runner`, `--watch`, `--all`, and words after `--` are refused as not built. No stop from the keyboard, no task logs, no trim of the cache, no bucket. One process per workspace | K2, K3, K4 |
| `deploy/` | `--force`, `--approve`, and `approve`. The kept files of a build live only in the cache of the machine that made it, and a deploy on another machine is refused with a fix. `{context}` is the root of the repository. The deploy commands of the file. The refusal of an environment that accepts other branches | K5, K6 |
| `service/`, `tool/`, `extension/` | Nothing yet. Tasks use the programs of `PATH` | K7, K8, K10 |
| `urepo-lang-python-uv` | `locked` from `uv.lock` | E2 |
| `urepo-lang-js-npm` | pnpm, Yarn, and Bun, and `locked` from the lockfiles | E3 |
| `urepo-deploy-wrangler` | A route with a `*`, which names no one host to wait for, and a Worker with a `main` script | E5 |
| `urepo-forge-github` | The statuses `urepo/<project>`, the `finish` job, approvals, the check of branch rules, pages of more than 100 items, the CI cache of the languages, and a cache that the plan job reads | E7, E8 |
| `urepo-cli` | `up`, `down`, `init`, `install`, and `check` | S1 |
| `urepo-deploy-railway`, `urepo-deploy-pulumi`, `urepo-lang-rust-cargo`, `urepo-services-compose` | Empty packages. Steps 3 to 5 of the example deploy `a` and `b` with Railway, so that test is ignored | E1, E4, E6, E9 |

## Design conflicts, as the design now reads

1. **The spacing of `urepo list a`.** Every output has three spaces between columns, and `urepo list a` shows the `after` of each task. The design and the golden file `list-a.txt` agree.
2. **`needs` in the answer to `find`.** A link is `{"path": "d", "from": "a/pyproject.toml"}`. It names the folder, because the core names each project. Each question and answer has `version`, and `find` carries `folders`.
3. **The word `workspace`.** The design's answer to `find` names `workspaces` and `workspace`, and the policy test `names.rs` allows it.
4. **The files of `acme`.** The design's tree shows `c/wrangler.jsonc` and `.gitignore`.
5. **When a task waits.** The core adds no `after`. The `build` and `test` of a language wait for the same task of each project that they need.
6. **How wrangler is called.** The slice runs the `wrangler` that npm installed for the project, with `--assets <kept files>` and `--message "urepo deploys <commit>"`.

## Where the design is silent, and what the slice chose

- `--dry-run` prints `c@qa can go from 8d2c7f0 to 3e1f0c2, which dev runs.`, or the rule that holds it, as an error. The deploy job prints the sentence with `Deployed.` in place of `Requested.`.
- `urepo deploy all@<environment>` prints a sentence for each deploy that went, then on standard error the error of each project that did not go, and `b@dev waits, because a@dev did not go.` for each project that needs it, and exits with 1.
- A deploy adds itself to the record of the forge as running, then waits while an older deploy of that project to that environment runs, for at most 60 minutes. The forge gives each deploy a larger id than the one before, so the older one goes first.
- A commit of `main` changes a project when it changes a file in its folder, a root file of its workspace, or `urepo.toml`.
- The deploy workflow runs `urepo deploy all@<first environment>` after each check of `main` that passed. The deploy job is the process where `GITHUB_ACTIONS` is `true`, `GITHUB_REF` is `refs/heads/main`, `GITHUB_WORKFLOW_REF` ends with `@refs/heads/main`, and `GITHUB_EVENT_NAME` is an event of the deploy workflow. Its concurrency group is `deploy-<project>-<environment>`.
- When several files of a task change, the reason names the first one, in the order of their paths. A file of the project comes first, then a root file, the command, another key, a tool, a variable, a project that it needs, and a task that it waits for. A task whose result left the cache shows `no cached result`. A task that is not cached shows `runs each time`.
- `from` of a task: the language for its default tasks (`python`), the manifest for scripts (`c/package.json`), and `urepo.toml` for a task that the file changes in any key.
- `urepo list` shows the check tasks in the order of `[check]`, then the other tasks by name. `urepo run` shows the tasks that ran, failed, or were skipped in the order of the run, then the cached tasks by name.
- A time is whole seconds, such as `3s`, or `1m4s`. A task that ran shows at least `1s`.
- The root of a repository is the highest folder with a `urepo.toml`, from the folder of the command up to the top of its git repository.
- The project at the root of the repository has the name of the repository, from `name`.
- The npm `build` script writes `dist`. A repository whose build writes another folder sets `outputs` in the file. `npm ci` installs a workspace with a `package-lock.json`, and `npm install` one without.
- uv: a requirement of `dependencies`, of `optional-dependencies`, of `[dependency-groups]`, or of `dev-dependencies` links to a workspace or path source. npm: a root `package.json` with `workspaces` is no project.
- A GitHub deployment that GitHub makes `inactive` ran, so it counts for rule 2.
- `[lang.<name>.task]` gives its tasks to every project of that language.
- Each command refuses an option that its help does not list. Each `--json` prints the view that the text prints, with every column of the text.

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

## Decisions of the design

- **The name of a project.** A project has the name of its folder, or the shortest end of its path that no other project has. A manifest name is never used.
- **A project's own `urepo.toml`.** Only the root file is read. A `urepo.toml` below the root is an error of every command.
- **Dependencies of a job.** Each language extension gives the install command of a workspace, and urepo runs it. No file of steps exists.
- **The plan and the cache.** The plan job starts a job for each project with a check task until E7 gives it the results of `main`. Each job then finds its tasks `cached`.
- **A deploy that a job leaves `in_progress`.** Each later deploy of that project to that environment waits for it, and fails after 60 minutes, until the `finish` job of E8 marks it `failed`.
