# The contract

Every workstream of [`PLAN.md`](PLAN.md) reads this file. It says what `crates/api` holds, who owns each folder, which tests each workstream turns on, how the tests run, and which stand-ins they use. [`DESIGN.md`](DESIGN.md) is the specification. When this file and the design disagree, the design is right.

## 1. The types and traits of `crates/api`

Only the integrator changes `crates/api`. It holds the whole design now, so no workstream changes an existing type. The column "Built by" names the workstream that implements a trait, or that fills a type. A question that no extension answers yet has a default method that returns `ExtensionError::NotBuilt`, which says "not built yet" and names the fix. A command refuses a part that is not built where it uses that part, and never when it reads the file.

### The six primitives

| Type | What it is | Built by |
| --- | --- | --- |
| `Project` | A folder that is tested or deployed as one unit: name, path, lang, its `Workspace`, what stands for its locked packages, needs, `deploy` (a `DeployConfig`), tasks, `services`, and the `tools` of the project | K1 |
| `Link` | One project needs another, with the file that says so | K1 |
| `Task` | A command of a project: run, after, inputs, outputs, env, secrets, from, the tools that it reads, services, shards, retries, runner, and `together` | K1, K3 |
| `TaskName`, `TaskNameError` | `project:task`, as a person types it | K3 |
| `Build` | A project at one commit, made ready to run: project, commit, digest, the kept files, and the image | K5 |
| `Environment` | A place where builds run: its name, `auto`, and `approve` | K6 |
| `Service`, `ServiceState`, `ServiceStatus` | Something that a project needs on your machine, and whether it is up, and where | K8, E9 |
| `Tool` | A program at an exact version | K7 |
| `Commit`, `CommitError` | A git commit, printed with seven digits | Integrator |

### The extension points

An extension is named by a value, `fn name(&self) -> &str`, so an extension that is a program fits.

| Trait | Its methods | Built by |
| --- | --- | --- |
| `Language` | `name`, `find` (`FindQuestion` to `FindAnswer`), and `tasks` (`TasksQuestion` to `TasksAnswer`) | E1, E2, E3. K10 for a program |
| `Deploy` | `name`, `settings` (the keys of `[project.<name>.deploy]` that it reads), `build` (`BuildQuestion` to `BuildAnswer`, with `&dyn Tasks`), `run` (`RunQuestion` to `RunAnswer`), and `verify` | E4, E5, E6. K6 for the commands of the file. K10 for a program |
| `Forge` | `name`, `checks` (with the projects and their workspaces), `marks`, `record`, `add_record`, `set_state`, `request` (with `approve`, `force`, and `by`), `person`, `only_main`, `registry`, and `deploys_here` | E7 for `checks` and `marks`. E8 for the others |
| `Services` | `name`, `up`, `down`, and `status` (`ServicesQuestion` to `ServicesAnswer`) | E9 |

### The data of the questions

| Type | What it is | Built by |
| --- | --- | --- |
| `FindQuestion`, `FindAnswer` | The question `find`, with the root and the folders to look in, and its answer: workspaces, projects, and the files that it read | E1, E2, E3 |
| `Workspace` | Its path, root files, lockfile, stub manifests, folders to keep in CI, and install command | E1, E2, E3 |
| `FoundProject`, `FoundLink` | A project that a language found: path, workspace, needs as `{path, from}`, and `locked`, the fingerprint of its locked packages | E1, E2, E3 |
| `TasksQuestion`, `TasksAnswer`, `FoundTask`, `Together` | The question `tasks` for one project, and each task with its run, after, outputs, from, `tools`, and `together`: one command, such as `cargo test {each}`, that serves the projects of a workspace | E1, E2, E3 |
| `ProjectPlace` | A project as a deploy extension sees it: name, path, and the `settings` of `[project.<name>.deploy]`, such as `service`, `image`, and `dockerfile` | E4, E5, E6 |
| `BuildQuestion`, `BuildAnswer` | Make a build of a project at a commit, with `{context}`, the `environment` when the build names it, and the `registry` that the forge gives. The answer gives the kept files, or an image with its digest | E4, E5, E6, K5 |
| `RunQuestion`, `RunAnswer` | Make an environment run a build, then verify it | E4, E5, E6 |
| `ForgeFile` | A file that a forge writes, such as a workflow | E7, E8 |
| `Marks`, `Mark` | What the check of one commit on `main` says of each project: passed or failed | E7 |
| `Deployment`, `DeployState` | One deploy in the record of the forge: an id, the environment, a `Build`, its state (waiting for approval, running, succeeded, or failed), `by`, and the reason of `force` | E8 |
| `Request` | A request to deploy a project to an environment, with its commit, `approve`, `force`, and `by` | E8 |
| `ServicesQuestion`, `ServicesOf`, `ServicesAnswer`, `Port` | The services of the projects of one worktree, with their Compose files and ports | E9, K8 |
| `ExtensionError` | `Failed` with a message and its fix, or `NotBuilt` | Every extension and every seam |

`urepo_api::question` holds the JSON of the questions of Language and Deploy, for an extension that is a program: `Question` (tagged by `ask`: `find`, `tasks`, `build`, `run`, and `verify`), `Asked` and `Answered<T>` (each with `version`), `VERSION = 1`, and `QuestionError`. urepo reads an answer of each version from 1 up to `VERSION`. K10 builds the side that runs a program. `crates/api/tests/golden` holds one golden file for each question and each answer.

### The file

`Config` types every key of the design's section "The file": `environments` (each an `Environment`), `tools`, `sources` (`[tool.<name>]` as `ToolSource`: `url` and `programs`), `check` and `runner` of `[check]`, `cache` (`CacheConfig`: `bucket` and `endpoint`), `ignore`, `env`, `passthrough`, `languages` (`LanguageConfig`: `detect` and the tasks), `deploys` (`[deploy.<name>]` as `DeployCommands`: `build`, `keep`, `run`, and `verify`), and `projects` (`ProjectConfig`: `deploy` as a `DeployConfig`, `needs`, `without`, `lang`, the tasks, `services` as `ServicesConfig`, and `tools`). A `DeployConfig` is the name of an extension, or a table with `use` and the keys of that extension as `settings`, or its own `DeployCommands`. A `TaskConfig` has every key of a task.

### The seams between the folders of the core

Each border between two workstreams of [`PLAN.md`](PLAN.md) is a trait or a data type of `crates/api`.

| Seam | From | To | What it is | Built by |
| --- | --- | --- | --- | --- |
| `Config`, `FILE` | `config/` | every folder | `urepo.toml`, read | K9 |
| `Vec<Project>` | `project/` | `task/`, `deploy/` | The projects, joined with the file | K1 |
| `Keys`, `Key`, `Waits`, `Reason` | `task/change/` | `task/run/` | The key of each task of a run, and the reason of a rerun | K2 |
| `Results` | `task/cache/` | `task/run/` | Keep, find, and put back the results of tasks, and the installs of each workspace | K4 |
| `Tasks`, `TaskOutcome`, `TasksError` | `task/run/` | `deploy/`, each `Deploy` | Runs one task with what it waits for, and installs the dependencies of a project | K3 |
| `Builds` | `deploy/build/` | `deploy/` | Make, find, and keep a build, and `{context}` | K5 |
| `Tools`, `Programs`, `Pinned` | `tool/` | `task/` | The programs that a task gets on `PATH`, and what stands for each pinned tool that it reads | K7 |
| `Ports`, `Port` | `service/` | `task/run/` | The ports of this worktree | K8 |
| `History`, `Change`, `HistoryError` | `git/` | `deploy/` | The commit of the checkout, the newest commit of `main`, the commits between two commits with their parents and files, a file at a commit, and whether a commit is on `main` | K2 |
| `Extensions` | `extension/`, `urepo-cli` | the core | The extensions that ship, joined with those of the file | K10, integrator |

`urepo_api::path` holds the paths from the root of a repository that the core and the extensions share. The integrator owns it. The policy test `folders.rs` holds the seams: a folder of the core uses only itself and the modules at the top of `crates/core/src`, and a file of `task/change/`, `task/run/`, `task/cache/`, or `deploy/build/` uses no other of these parts. Only a `tests.rs` joins them. The policy test `fixes.rs` holds that every error of the new packages names its fix.

## 2. Who owns each folder

### `crates/core/src`

| Folder | Holds now | Owner |
| --- | --- | --- |
| `lib.rs`, `hash.rs`, `files.rs`, `links.rs`, `words.rs`, `task/mod.rs`, `deploy/mod.rs` | The modules of the core, hashes and canonical JSON, copies between the repository and the cache, the links between projects, and the nearest spelling of a word | Integrator |
| `config/` | `read` and `parse` of every key of `urepo.toml`, `check_files`, and `ConfigError` with one `Problem` for each line, with its fix | K9 |
| `git/` | `Repository`: the files of the repository, the files that git tracks, the top folder, and `History` | K2 |
| `project/` | `find`: asks each language `find` and `tasks`, names each project by its folder, and joins the file | K1 |
| `task/change/` | `Change`, which is `Keys`: what a task reads, its key, and the reason of a rerun | K2 |
| `task/run/` | `select`, `order`, `Runner`, which is `Tasks`, and `TaskError`: the order of `after` and `^`, the install of each workspace, and the run | K3 |
| `task/cache/` | `Cache`, which is `Results`: `~/.urepo/cache`, with `machine/` for what stays on one machine | K4 |
| `deploy/build/` | `Local`, which is `Builds`: builds and their kept files on this machine | K5 |
| `deploy/` the other files | `Deployer`: what each environment runs, the two rules, `p@env` and `all@env`, one deploy of a project to an environment at a time, and `verify` | K6 |
| `tool/` | `Shell`, which is `Tools`: the programs of the `PATH` of the shell | K7 |
| `service/` | `Unclaimed`, which is `Ports`: no port yet | K8 |
| `extension/` | `load`: the extensions that ship, and the keys of the file that they read | K10 |

### `crates/ext`, `crates/cli`, and the rest

| Folder | Holds now | Owner |
| --- | --- | --- |
| `crates/ext/lang-rust-cargo` | `Cargo`: no Rust project without a `Cargo.toml`, and "not built yet" with one | E1 |
| `crates/ext/lang-python-uv` | Members and path links of a uv workspace, and `test` and `lint` | E2 |
| `crates/ext/lang-js-npm` | npm workspaces and each script as a task | E3 |
| `crates/ext/deploy-railway` | `Railway`, with its settings `service`, `image`, and `dockerfile`. `build` and `run` are not built | E4 |
| `crates/ext/deploy-wrangler` | Keeps the files of `build`, runs `wrangler deploy --env`, and waits for each route | E5 |
| `crates/ext/deploy-pulumi` | `Pulumi`. `build` and `run` are not built | E6 |
| `crates/ext/forge-github/src/check` | The check workflow and the marks of a commit | E7 |
| `crates/ext/forge-github/src/deploy` | The deploy workflow with one job for each environment, deployments, and requests. `person`, `only_main`, and `registry` are not built | E8 |
| `crates/ext/forge-github` `lib.rs`, `api.rs`, `settings.rs` | The `Forge`, which only calls `check/` and `deploy/`, one REST call, and the login | Integrator |
| `crates/ext/services-compose` | `Compose`. `up`, `down`, and `status` are not built | E9 |
| `crates/cli/src`, but the list of extensions in `extensions.rs` and `COMMANDS` in `lib.rs` | One file for each command, which builds one view. `up`, `down`, `init`, `install`, and `check` print their help and refuse to run | S1 |
| `crates/cli/tests/acceptance`, `crates/cli/tests/support`, `crates/cli/tests/fixtures`, `examples/acme` | The acceptance test, the shared support, and the fixtures | S5 |
| `crates/policies` | The rules of the repository | S3 |
| `install.sh`, `install.ps1` | The installers | S2 |
| `README.md`, `docs/` | The docs | S4 |

The golden files in `crates/cli/tests/contract/golden`, `crates/core/tests/file_errors/cases`, and `crates/api/tests/golden` belong to the lead. They change only with the design. A workstream turns on the tests of its id, and changes no golden file.

The code of the old design is in `crates/old-core`, `crates/old-cli`, and `crates/old-ext`. A workstream copies from it, and nothing uses it.

### What each workstream reads and changes

Each workstream reads its folder, `crates/api`, and `design/`. This table says what it changes outside its folder.

| Id | Changes outside its folder |
| --- | --- |
| K1, K2, K5, K6, K9, E1, E2, E3, E4, E5, E6, E7, E9, S1, S2, S3, S4, S5 | None |
| K3 | `crates/cli/src/run.rs`, for `--watch` only: the command prints each round, and the core cannot print |
| K4 | `crates/cli/src/repository.rs`, the call of `Cache::new` in `run_with`: the bucket needs `[cache]` and the forge, and only the command holds both |
| K7 | `crates/cli/src/repository.rs`, the call of `tool::Shell::new` in `run_with`, when the lock needs the root of the repository |
| K8 | `crates/cli/src/repository.rs`, the value of `ports` in `run_with`, when the ports need the worktree |
| K10 | `crates/cli/src/repository.rs`, the call of `extension::load` in `open`, when a program needs `sys` |
| E8 | `crates/cli/tests/support/forge.rs`: one arm for the approval of a deploy, as section 5 says |

## 3. What each workstream turns on

A test that waits for a workstream has `#[ignore = "<id>: <why>"]`. The workstream removes the ignore, and the test passes with no change to its golden file. The test targets are:

- `acceptance`: `crates/cli/tests/acceptance`, the example of the design.
- `contract`: `crates/cli/tests/contract`, contract C3, and in `file.rs` the errors of contract C2 that need projects.
- `failures`: `crates/cli/tests/failures`, contract C4.
- `file_errors`: `crates/core/tests/file_errors`, contract C2.

| Id | Tests to turn on | The golden files to match |
| --- | --- | --- |
| K1 | `contract` 2: `needs_cycle`, `without_not_a_link`. `failures` 1: `a_manifest_that_cannot_be_read_fails_only_its_project` | `file_errors/cases`: `needs-cycle`, `without-not-a-link` |
| K2 | `failures` 1: `a_shallow_clone_runs_every_check_task_and_says_why` | None |
| K3 | `contract` 2: `check_summary_with_shards`, `run_passed_on_a_retry`. `failures` 1: `two_runs_at_the_same_time_run_each_task_one_time` | `check-summary-with-shards`, `run-passed-on-a-retry` |
| K4 | `contract` 1: `run_cache_does_not_answer`. `failures` 1: `a_bucket_that_does_not_answer_runs_the_tasks_and_warns_one_time` | `run-cache-does-not-answer` |
| K5 | `contract` 1: `deploy_build_is_gone`. `failures` 1: `a_build_that_is_gone_is_made_again_from_its_commit` | `deploy-build-is-gone` |
| K6 | `contract` 7: `deploy_refused_verify_failed`, `deploy_waits_for_approval`, `deploy_approve`, `deploy_approve_refused`, `deploy_force`, `deploy_rollback`, `deploy_run_failed`. `failures` 2: `a_failed_verify_closes_the_next_environment`, `an_approval_from_a_person_who_is_not_named_is_refused` | `deploy-refused-verify-failed`, `deploy-waits-for-approval`, `deploy-approve`, `deploy-approve-refused`, `deploy-force`, `deploy-rollback`, `deploy-run-failed` |
| K7 | `contract` 5: `install`, `install_new_pin`, `install_lock_behind_in_ci`, `install_json`, `tool_not_in_the_lock` | `install`, `install-new-pin`, `install-lock-behind-in-ci`, `install-json`, `tool-not-in-the-lock` |
| K8 | `contract` 1: `up_two_worktrees`. `failures` 1: `two_worktrees_that_start_at_one_moment_get_their_own_ports` | `up-two-worktrees` |
| K9 | `file_errors` 15: every test with `K9`. `contract` 4: `check_problems`, and in `file.rs` `needs_unknown_project`, `project_matches_no_project`, `urepo_toml_below_root` | Every case of `file_errors/cases` that its tests read, and `check-problems` |
| K10 | None yet. Its tests ask a program in JSON, with the golden files of `crates/api/tests/golden` | `crates/api/tests/golden` |
| E1 | `contract` 2: `list_folded_workspaces`, `list_engine`. `failures` 2: `the_sites_fixture_has_four_crates_five_sites_and_two_packages`, `the_large_fixture_names_two_folders_of_one_name_by_their_paths` | `list-folded-workspaces`, `list-engine` |
| E2 | `contract` 1: `run_shards_cannot_split` | `run-shards-cannot-split` |
| E3 | `failures` 2: `a_lockfile_of_an_unknown_form_reruns_every_project_of_it`, `a_change_to_the_root_lockfile_reruns_only_the_projects_that_use_the_package` | None |
| E4 | `acceptance` 1: `a_and_b_go_from_a_change_to_a_deploy`. `contract` 4: `deploy_after_change_to_a_and_d`, `deploy_a_to_qa_and_prod`, `deploy_b_to_qa`, `deploy_refused_check_of_a_needed_project_failed` | `deploy-after-change-to-a-and-d`, `deploy-a-to-qa-and-prod`, `deploy-b-to-qa`, `deploy-refused-check-of-a-needed-project-failed` |
| E5, E6 | None. Their tests are their own | None |
| E7 | `failures` 2: `a_job_that_is_cancelled_or_never_starts_fails_the_required_check`, `a_pull_request_from_a_fork_gets_no_secret_and_writes_nothing` | None |
| E8 | `contract` 3: `deploy_refused_environment_accepts_other_branches`, `deploy_refused_request_from_a_branch`, `init_writes_the_deploy_workflow`. `failures` 1: `a_request_from_a_branch_is_refused` | `deploy-refused-environment-accepts-other-branches`, `deploy-refused-request-from-a-branch`, `init-writes-the-deploy-workflow` |
| E9 | `contract` 4: `up_a`, `down`, `up_json`, `down_json` | `up-a`, `down`, `up-json`, `down-json` |
| S1 | `contract` 11: `init_new_repository`, `init_update`, `check_ok`, `check_workflow_behind`, `list_json`, `list_a_json`, `run_failed_json`, `deploy_json`, `deploy_request_json`, `init_json`, `check_json` | The golden file of each of these tests, and every golden file of `contract` stays matched |
| S2, S3, S4, S5 | None. Their tests are their own | None |

A test that needs two workstreams waits for the later one. When a workstream finds that its test needs a part of another workstream, it reports that to the lead.

## 4. How the tests run

```text
cargo test --workspace --locked                         every test that is on
cargo test -p urepo-cli --test acceptance               the example of the design
cargo test -p urepo-cli --test contract                 contract C3, and the C2 errors that need projects
cargo test -p urepo-cli --test failures                 contract C4
cargo test -p urepo-core --test file_errors             contract C2
cargo test -p urepo-api --test questions                the JSON of each question and answer
cargo test -p urepo-cli --test contract -- --ignored <name>   one test that waits for a workstream
```

The tests of `crates/cli/tests` run only on Unix. Each one makes a git repository in a temporary folder, starts the built `urepo` with an empty environment, and serves a simulated GitHub on a local port. They call no real host. The tests of `install` and `check_problems` download the real tools.

A golden file is compared like this:

- A line that starts with `$ ` is a command. The lines after it are what it prints: standard output, then standard error.
- Each time, such as `3s` or `1m4s`, becomes `#s` on both sides. The digits after `localhost:` become `#`. The version of urepo becomes `<version>`.
- Each commit has the name that the design gives it, such as `8d2c7f0`. The test maps each real commit id to that name, and each name in a command to the real id.
- A file whose name ends in `-json` is compared as a JSON value, with each number at the key `seconds` as 0.
- The test checks the exit status: 0 when the command did what was asked, 1 for a refusal, a failed task or deploy, or `urepo check` with problems, and 2 for a wrong command line or a file that breaks a rule.

`crates/cli/tests/contract/README.md` lists the golden files, and the fixed phrases that every output uses. `crates/core/tests/file_errors/README.md` lists every key of `urepo.toml`. The unit tests of the core run on the simulator of `urepo-sys`, with `sim::check` over many seeds.

## 5. The stand-ins and the simulated forge

`crates/cli/tests/support/mod.rs` is the one support module of the three test targets. Each target includes it with `#[path = "../support/mod.rs"] mod support;`. It holds:

- `Repo`: a git repository from `examples/acme` or from a fixture of `crates/cli/tests/fixtures`, with its own home, and a folder `bin` that comes first on `PATH`. `urepo`, `deploy_job`, and `check_job` run the built `urepo` as a laptop, as the deploy job on `main`, and as a job of the check.
- The stand-in programs in `STAND_INS`: `uv`, `python`, `pytest`, `node`, `npm`, `npx`, `pnpm`, `wrangler`, `cargo`, `cargo-nextest`, `railway`, `pulumi`, `docker`, `gh`, and `sh-task`. Each one writes a line to `calls.log` when it starts, and one that starts with `done` when it ends. `calls` and `calls_of` read them.
- Flags for each folder: `fail`, `flaky`, `slow`, `hang`, and `heal`. A program that fails prints what the real one prints: `FAILURES` holds the line of `wrangler deploy` and of `uv sync`, and every other command prints the failure of a test.
- Behaviour that a test needs: `npm run build` copies `index.html` to `dist`, `wrangler deploy` logs the page that it sends, and `gh api user` prints the login that `login` sets.

`crates/cli/tests/support/forge.rs` is the simulated GitHub. It keeps the marks of each check run, deployments of any state and payload, requests, and the branch rules of each environment. It answers `GET /actions/runs`, the artifact `urepo-marks`, `GET` and `POST` of deployments and their statuses, the branch policies of an environment, the protection of `main`, and `POST /dispatches`. A test sets its state with `mark`, `mark_states`, `mark_on`, `deployed`, `deployment`, `open`, and `unprotect_main`, and reads it with `deployments`, `dispatches`, `requests`, and `requested_commit`.

To extend them, a workstream adds what it needs to these two files and to nothing else:

- A new program: a name in `STAND_INS`, and its behaviour in the script of `stand_ins`.
- A new failure that a golden file shows: one line in `FAILURES`.
- A new call of the forge: one arm in `answer` of `forge.rs`, and a method of `GitHub` that sets or reads it. E8 adds the approval of a deploy this way.

The unit tests of `urepo-forge-github` have their own simulated GitHub in `crates/ext/forge-github/src/tests.rs`, which answers through the simulator of `urepo-sys`.

## 6. Choices that hold where the design is silent

- `--dry-run` of a deploy prints `c@qa can go from 8d2c7f0 to 3e1f0c2, which dev runs.`, or the rule that holds it, as an error. The deploy job prints the sentence with `Deployed.` in place of `Requested.`.
- `urepo deploy all@<environment>` prints a sentence for each deploy that went, then on standard error the error of each project that did not go, and `b@dev waits, because a@dev did not go.` for each project that needs it, and exits with 1.
- A deploy adds itself to the record of the forge as running, then waits while an older deploy of that project to that environment runs, for at most 60 minutes. The forge gives each deploy a larger id than the one before, so the older one goes first.
- A commit of `main` changes a project when it changes a file in its folder, a root file of its workspace, or what `urepo.toml` says about that project.
- The deploy workflow has one job for each environment, in order, each in the GitHub environment of the same name. After each check of `main` that passed, the job of the first environment runs `urepo deploy all@<first environment>`. The job of a later environment with `auto` runs after the job before it, in the same run, and runs `urepo deploy <project>@<environment> --commit <commit>` for each deploy that the job before made. No job sends a request, and no job can write the contents of the repository. A deploy job is the process where `GITHUB_ACTIONS` is `true`, `GITHUB_REF` is `refs/heads/main`, `GITHUB_WORKFLOW_REF` ends with `@refs/heads/main`, and `GITHUB_EVENT_NAME` is an event of the deploy workflow. Its concurrency group is `deploy-<project>-<environment>`.
- A deploy installs the dependencies of the workspace of its project before `build` and `run`, as a task does. A deploy that waited for the deploy before it does nothing when the environment already runs the build.
- When several things that a task reads change, the reason names the first one: a file of the project, a root file, the command, another key, a tool, a variable, a project that it needs, and a task that it waits for. Among files, the first by path comes first.
- `from` of a task: the language for its default tasks (`python`), the manifest for scripts (`c/package.json`), and `urepo.toml` for a task that the file changes in any key.
- `urepo list` shows the check tasks in the order of `[check]`, then the other tasks by name. `urepo run` shows the tasks that ran, failed, or were skipped in the order of the run, then the cached tasks by name.
- A time is whole seconds, such as `3s`, or `1m4s`. A task that ran shows at least `1s`.
- The root of a repository is the highest folder with a `urepo.toml`, from the folder of the command up to the top of its git repository. The root is a project only when a language finds a manifest with tasks there, and it has the name of the repository, from `name`. A folder project with that name is an error of every command.
- The npm `build` script writes `dist`. A repository whose build writes another folder sets `outputs` in the file. `npm ci` installs a workspace with a `package-lock.json`, and `npm install` one without.
- uv: a requirement of `dependencies`, of `optional-dependencies`, of `[dependency-groups]`, or of `dev-dependencies` links to a workspace or path source. npm: a root `package.json` with `workspaces` is no project.
- A failed install of a workspace fails the first task of that workspace with the end of its output, and skips the others.
- A GitHub deployment that GitHub makes `inactive` ran, so it counts for rule 2.
- Each command refuses an option that its help does not list. Each `--json` prints the view that the text prints, with every column of the text.
