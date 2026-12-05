# The contract

## Left to do: words, design, docs

- Serve `SHA256SUMS` of the pinned urepo in the test support, and turn on `install_first_time` and `the_tutorial_adds_urepo` (both ignored).
- Cut the design and the docs shorter: remove extensions as programs (design "As a program", `docs/guides/extensions.md`, key tables), and Yarn and Bun.
- Deploy words: `deploy-approve.txt` ends with `Requested.`; the branch refusal as `c@qa cannot take 3e1f0c2: ...`; `deploy-run-failed.txt` fix line; `--force ... and record why` in the deploy help; one JSON shape for `all@qa` and `failed` deploys.
- Folder names in `project/names.rs`: the rule in the fix line, every bad folder in one run, the folder in quotes.
- Close names in one form for `list`, `deploy`, `up`, and `run ''`; `urepo lsit` gets `fix: urepo list`.
- `list a`: `would run` in `state` and a `why` column; `requested` in the deploy table.
- `a:test has shards = 2, and pytest-split is not in a/uv.lock` (lang-python-uv); the wrangler fix for a missing `dist`; `install` outside a repository says what it made; the JSON of `init` keeps one shape.


Every step of [`PLAN.md`](PLAN.md) reads this file. It says what `crates/api` holds and which track owns each module, who owns each file, what each step reads, builds, calls, and turns on, how the tests run, and which stand-ins they use. [`DESIGN.md`](DESIGN.md) is the specification. When this file and the design disagree, the design is right.

## State

This section describes the tree at commit `f0c833d` of the branch `redesign` and the commit that adds this section. The old design is gone from the tree. No test is ignored.

| Command | What it does today |
| --- | --- |
| `urepo run` | Runs the tasks that changed, in order, and keeps their results in the cache of the machine and in the bucket of `[cache]`. It shows the reason of each task that runs. It runs shards, retries, `--watch`, `--all`, and `--dry-run` |
| `urepo list` | Shows the projects, their links, and their tasks, and folds the members of a workspace that are not deployed into one row. It shows each manifest that cannot be read, with its fix |
| `urepo deploy` | Sends a request from a laptop, and deploys in the deploy job of `main` by the rules of the design. It makes a build again from the files of its commit when the build is gone |
| `urepo up` | Starts the local services of a project with Compose, on ports of their own for each worktree |
| `urepo down` | Stops the local services that `urepo up` started |
| `urepo init` | Writes `urepo.toml`, and the check and deploy workflows of GitHub |
| `urepo install` | Writes `urepo.lock`, installs the pinned tools, and makes the entries of `~/.urepo/bin` |
| `urepo check` | Reads the repository and lists each problem with its fix |

What is not built. Each one answers "not built yet" with its fix:

- `preview` of the deploy extension `railway`, so `urepo deploy --dry-run` of a Railway project cannot preview.
- A deploy of a Worker script with `wrangler`: a wrangler config that names `main`.
- The logs of local services, and `services = true` on a task.
- The programs of a task for a plan, so a plan reads the lock as it is.

What only the owner of the repository on GitHub can set, and what the release of urepo needs. The workflow `release.yml` runs from the file of the tagged commit, so its own checks only guard:

- The environment `release` accepts only tags `v*`, in Settings, Environments, `release`, Deployment branches and tags. The jobs that publish run in it.
- A tag ruleset lets only maintainers create, change, or delete tags `v*`, in Settings, Rules, Rulesets.

## Left to do: GitHub workflows

- The owner sets on GitHub: the environment `release` accepts only tags `v*`, and a tag ruleset lets only maintainers create tags `v*`. Also a ruleset that refuses a tag named `main`.
- Move the shell and `jq` of the workflows into urepo (plan, marks of a job, new results), so each job is fixed steps that call `urepo`.
- The deploy step reads errors as `{"error", "fix"}`; read `{"problems": [...]}` when the new shape lands.
- `urepo init` asks the forge only for the environment rules and `main`'s protection; the bucket keys of each environment are listed, not checked.
- Not run on a real GitHub: the artifact list by name, the `environment` expression of the check jobs, `queue: max`, and the install step against a real `urepo.lock`.

What is known to be untested:

- The Windows side of the tools folder `~/.urepo/bin` and of the calls below a folder in `crates/sys/src/real/below.rs`. They are read, and not compiled or run, on macOS. On Windows the check of a name before a rename is not atomic.
- The PowerShell installer `install.ps1`. CI only parses it.

### Left to do: integration

- `reqwest` builds `aws-lc-sys` for its TLS: remove it, or take a lighter provider, if a removal is possible.
- `Cargo.lock` still holds two `getrandom` and two `syn` versions, through other packages.
- `Builder::remake` in `crates/cli/src/deploy.rs` gives `Local::new` no bucket.
- The release binary was 13.6 MB before the dependency trim. Measure it again.
- Measure the source lines per package and per folder of the core, and list the parts that two tracks built twice, for the simplification pass.

## 1. `crates/api`

### The rule

- A track adds to its own modules of `crates/api` freely.
- A track adds to the module of another track only one of two things: a new trait method with a default body that returns `ExtensionError::NotBuilt` (use `ExtensionError::later`), or a new optional field with a default. Its report lists each such addition.
- No track changes or removes what exists in the module of another track.
- `crates/api` holds no question and no field that no code or test uses. The track that builds a part adds what the part needs.
- `crates/api/src/lib.rs` re-exports each module whole, with `pub use <module>::*`. A new public item of a module is exported with no change to `lib.rs`.

A question that no extension answers yet has a default method that returns `ExtensionError::NotBuilt`, which says "not built yet" and names the fix. A command refuses a part that is not built where it uses that part, and never when it reads the file.

### The modules

| Module | Track | Holds |
| --- | --- | --- |
| `common/` | Integrator | `Commit`, `CommitError`, `ExtensionError`, and `path`: `join`, `inside`, `below`, `resolve`, and `members` |
| `project.rs` | P | `Project` and `Link` |
| `language.rs` | P | `Language` (`name`, `find`, `tasks`, and `shard`, which answers "not built yet" until a language has one), `ShardQuestion`, `ShardAnswer` (the commands of one shard, or why the task cannot split), `FindQuestion`, `FindAnswer`, `Workspace` (with `install` and `made`, the folders that the install makes, and `empty`, the files that `{context}` writes empty beside each stub), `FoundProject` (with `failure`, a `ManifestFailure` when its manifest cannot be read), `ManifestFailure`, `FoundLink`, `TasksQuestion`, `TasksAnswer`, `FoundTask`, and `Together` |
| `config.rs` | P | `FILE`, `Config`, `ToolSource`, `CacheConfig`, `LanguageConfig`, `ProjectConfig`, `DeployConfig`, `DeployCommands`, `ServicesConfig`, and `TaskConfig` |
| `task/` | T | `Task`, `TaskName`, `TaskNameError`; `Tasks` (`run`, `install`), `TaskOutcome`, `TasksError`; `Keys` (`keys`, `reason`), `Key`, `Waits`, `Reason`; `Results` (`restore`, `list`, `claim`, and `save` of a `TaskResult`, with a `Restore` and a `Listing`; `last`, `set_last`, `installed`, `set_installed`); `Bucket` (`get`, `put`), which `deploy/` uses for the kept files of builds; `History` (`checkout`, `main`, `changes`, `files`, `on_main`, `read`, and `tree`, the files of an older commit in a folder of their own), `Change`, and `HistoryError` |
| `deploy/` | D | `Build`, `Builds` (`make`; `remake`, a build from the files of an older commit, which leaves the checkout as it is; and `files`, a folder with the kept files and `{context}` at the commit of the build), `Environment`, `Deploy` (`name`, `settings`, `build`, `run`, `verify`, and `preview`, which answers "not built yet" until an extension has one), `ProjectPlace`, `BuildQuestion`, `BuildAnswer`, `RunQuestion`, and `RunAnswer` |
| `forge/deploy.rs` | D | `ForgeDeploys` (`record`, `add_record`, `set_state`, `request`, `only_main`, `registry`, `person`, `job`), `Job` (`Laptop`, or `Ci` with its branch and whether it is a job of the deploy workflow of `main`), `DeployRecord`, `DeployState`, `Request`, and `Person` (the login of the person who asks, and of the person who started the job again, with `is_one_of`) |
| `forge/check.rs` | C | `ForgeChecks` (`checks`, `marks`), `ForgeFile`, `Marks`, and `Mark` |
| `forge/mod.rs` | Integrator | `Forge`: `ForgeChecks + ForgeDeploys` with `name`. One type implements both sides |
| `tool.rs` | L | `Tool`, `Tools` (`programs`), `Programs` (the folders for `PATH`, each `Pinned` tool, and `shell`, what stands for the other programs), and `Pinned`. The key of a task asks only `Tools` for the programs that it reads |
| `service.rs` | S | `Services` (`name`), `Ports` (`ports`), and `Port` |
| `extension/` | X | `Extensions` (`languages`, `deploys`, `forge`, `services`, `deploy`), and `question`: `Question`, `Asked`, `Answered`, `VERSION = 1`, and `QuestionError`, the JSON of the questions of Language and Deploy for an extension that is a program |

`Config` types every key of the design's section "The file". A `DeployConfig` is the name of an extension, or a table with `use` and the keys of that extension as `settings`, or its own `DeployCommands`. A `TaskConfig` has every key of a task.

`crates/api/tests/golden` holds one golden file for each question and each answer of `question`. urepo reads an answer of each version from 1 up to `VERSION`.

### The seams of the core

| Seam | From | To | Track |
| --- | --- | --- | --- |
| `Config`, `FILE` | `config/` | every folder | P |
| `Vec<Project>` | `project/` | `task/`, `deploy/`, `service/` | P |
| `Keys`, `Key`, `Waits`, `Reason` | `task/change/` | `task/run/` | T |
| `Results` | `task/cache/` | `task/run/` | T |
| `Bucket` | `task/cache/` | `deploy/build/` | T |
| `Tasks`, `TaskOutcome`, `TasksError` | `task/run/` | `deploy/`, each `Deploy` | T |
| `History`, `Change`, `HistoryError` | `git/` | `task/`, `deploy/` | T |
| `Builds` | `deploy/build/` | `deploy/` | D |
| `Tools`, `Programs`, `Pinned` | `tool/` | `task/` | L |
| `Ports`, `Port` | `service/` | `task/run/` | S |
| `Extensions` | `extension/`, `urepo-cli` | the core | X |
| `Checkout` | `urepo-cli` | each folder that opens its parts | Integrator |

`urepo_core::checkout::Checkout` holds what a command read of one repository: `sys`, `root`, `home` (`~/.urepo`), `config`, `files`, `tracked`, `projects`, and `extensions`. Each folder opens its parts from it: `tool::open`, `service::open`, and `task::run_with`. So `crates/cli/src/repository.rs` joins the parts with one line each, and a track changes what its part does with no change to that file.

The policy test `folders.rs` holds the seams: a folder of the core uses only itself and the modules at the top of `crates/core/src`, and a file of `task/change/`, `task/run/`, `task/cache/`, or `deploy/build/` uses no other of these parts. Only a `tests.rs` and the `mod.rs` of the folder join them. The policy test `fixes.rs` holds that every error of the new packages names its fix.

## 2. Who owns each file

### The tracks

| Track | Owns |
| --- | --- |
| P | `crates/ext/lang-rust-cargo` (P1), `crates/ext/lang-python-uv` and `crates/ext/lang-js-npm` (P2, one each), `crates/core/src/project`, `crates/core/src/config`, `crates/cli/src/list.rs`, `crates/cli/src/check.rs`, `crates/core/tests/file_errors`, `crates/cli/tests/fixtures`, `crates/api/src/{project,language,config}.rs`, `crates/cli/tests/contract/{projects,file}.rs`, `crates/cli/tests/failures/projects.rs`, `crates/cli/tests/support/stand_ins/projects.rs` |
| T | `crates/core/src/task`, `crates/core/src/git`, `crates/cli/src/run.rs`, `crates/api/src/task/`, `crates/cli/tests/contract/tasks.rs`, `crates/cli/tests/failures/tasks.rs`, `crates/cli/tests/support/stand_ins/tasks.rs` |
| D | `crates/core/src/deploy`, `crates/ext/forge-github/src/deploy`, `crates/ext/forge-github/tests/golden/deploy.yml`, `crates/ext/deploy-railway` with `crates/cli/tests/support/stand_ins/railway.rs` (E4), `crates/ext/deploy-wrangler` with `crates/cli/tests/support/stand_ins/wrangler.rs` (E5), `crates/ext/deploy-pulumi` with `crates/cli/tests/support/stand_ins/pulumi.rs` (E6), `crates/cli/src/deploy.rs`, `crates/api/src/deploy/`, `crates/api/src/forge/deploy.rs`, `crates/cli/tests/contract/deploys.rs`, `crates/cli/tests/failures/deploys.rs`, `crates/cli/tests/support/forge/deploy.rs`, `crates/cli/tests/support/stand_ins/deploys.rs` (`gh`) |
| C | `crates/ext/forge-github/src/check`, `crates/ext/forge-github/tests/golden/check.yml`, `crates/cli/src/init.rs`, `crates/api/src/forge/check.rs`, `crates/cli/tests/contract/checks.rs`, `crates/cli/tests/failures/checks.rs`, `crates/cli/tests/support/forge/check.rs` |
| L | `crates/core/src/tool`, `crates/cli/src/install.rs` (with `as_tool`, which the binary asks first), `install.sh`, `install.ps1` (L2), `crates/api/src/tool.rs`, `crates/cli/tests/contract/tools.rs`, `crates/cli/tests/support/stand_ins/tools.rs` (with `install_in`, how a test installs the tools) |
| S | `crates/core/src/service`, `crates/ext/services-compose`, `crates/cli/src/up.rs`, `crates/cli/src/down.rs`, `crates/api/src/service.rs`, `crates/cli/tests/contract/services.rs`, `crates/cli/tests/failures/services.rs`, `crates/cli/tests/support/stand_ins/services.rs` |
| X | `crates/core/src/extension`, `crates/api/src/extension/`, `crates/api/tests` |

The unit tests of a folder are in its own `tests.rs` or in its files, and belong to its track: `crates/core/src/task/tests.rs` to T, `crates/core/src/deploy/tests.rs` to D, `crates/ext/forge-github/src/check/tests.rs` to C, and `crates/ext/forge-github/src/deploy/tests.rs` to D.

### The integrator

| Files | Holds |
| --- | --- |
| The root `Cargo.toml`, `Cargo.lock`, and each `Cargo.toml` of `crates/` | The packages and their dependencies |
| `crates/api/src/lib.rs`, `crates/api/src/common`, `crates/api/src/forge/mod.rs` | The re-exports, the shared plain types, and `Forge` |
| `crates/core/src/{lib,checkout,files,hash,links,output,words}.rs` | The modules of the core, what a command read, copies between the repository and the cache with links kept as links, hashes, the links between projects, the rule of outputs, and the nearest spelling of a word |
| `crates/ext/forge-github/src/{lib,api,settings,tests}.rs` | `GitHub`, which implements `Forge` with its name, one REST call, the login, `fill`, and the shared helpers of the tests, such as `parsed` for a workflow as GitHub reads it |
| `crates/cli/src/{lib,main,arguments,command,failure,help,repository,extensions}.rs`, `crates/cli/src/render/` | `COMMANDS`, one line for each command; the parse of the command line; the exit status; the help of urepo; the repository that a command reads; the extensions that ship; and the report, the text, the JSON, and the tables of every command |
| `crates/cli/tests/acceptance`, `crates/cli/tests/contract/{main,integration}.rs`, `crates/cli/tests/failures/{main,integration}.rs`, `crates/cli/tests/support/{mod.rs,forge/mod.rs,stand_ins/mod.rs}`, `examples/acme` | The acceptance test, the shared helpers of the tests, the tests that need two tracks, and the parts of the support that join the files of the tracks |
| `crates/policies` | The rules of the repository |
| `crates/sys` | The calls to the machine, and the simulator |
| `AGENTS.md`, `design/`, `README.md`, `docs/` | The rules, the design, and, in S4, the docs |

The file of a command turns the errors of its track into a `Failure`: `impl From<ConfigError>` and `impl From<ProjectError>` are in `list.rs`, `impl From<TaskError>` in `run.rs`, and `impl From<DeployError>` in `deploy.rs`.

The golden files in `crates/cli/tests/contract/golden`, `crates/core/tests/file_errors/cases`, and `crates/api/tests/golden`, and `crates/cli/tests/contract/README.md`, belong to the lead. They change only with the design. A step turns on the tests of its tag, and changes no golden file.

### Files that two tracks can need

| File | Who | Why, and the edit that is allowed |
| --- | --- | --- |
| `crates/core/Cargo.toml`, `crates/cli/Cargo.toml`, `Cargo.lock` | Each track that adds a dependency | The core and the command are one package each. A step adds one line for its dependency, uses a version that the root `Cargo.toml` has when it can, and names the line in its report. The integrator merges `Cargo.lock` |
| `crates/sys` | T2 (the bucket), L1 (an archive), S1 (a claim of ports) | Only `urepo-sys` touches the machine. A step that needs a new call of the machine asks the integrator for it, and builds against a stand-in in its own tests until it is there |
| `crates/core/src/files.rs` | T (the cache), D (the kept files of a build) | It copies files with links kept as links, for both. A change to it is an integrator change |
| `crates/core/src/output.rs` | P (the file and the projects), T (the plan, the run, the save, and the restore) | The one rule of outputs. A change to it is an integrator change |
| `crates/ext/forge-github/src/check/mod.rs` | C, and D through `deploy::file` | `ForgeChecks::checks` writes both workflows. It calls the deploy workflow of D and does not edit it |

## 3. The steps

Each row says what the step reads, the files it owns, the traits it implements, the traits of other tracks that it calls, the tests it turns on, the golden files it must match, and its edits outside its files. Every step also reads `AGENTS.md`, `crates/api`, and `design/`. A test that waits for a step has `#[ignore = "<step>: <why>"]`. A test that needs two tracks has `#[ignore = "integration: needs <steps>"]`, and the integrator turns it on.

| Step | Reads | Owns | Implements | Calls | Turns on | Golden files | Edits outside its files |
| --- | --- | --- | --- | --- | --- | --- | --- |
| P1 | DESIGN "Projects", "As a program"; `design/facts/languages.md` | `crates/ext/lang-rust-cargo` | `Language` for `Cargo` | None | None. Its own unit tests | None | None |
| P2 | As P1 | `crates/ext/lang-python-uv` (E2), `crates/ext/lang-js-npm` (E3), and for E3 `crates/cli/tests/failures/js.rs` and `crates/cli/tests/support/stand_ins/js.rs` | `Language` for `Uv` and `Npm` | None | None. Its own unit tests, and E3 the cases of `failures/js.rs` | None | E3: `mod js;` in `failures/main.rs` and in `stand_ins/mod.rs`, and `blake3` in its `Cargo.toml` |
| P3 | DESIGN "The file", "Projects", `urepo list`, `urepo check` | `crates/core/src/project`, `crates/core/src/config`, `crates/cli/src/list.rs`, `crates/cli/src/check.rs`, `crates/core/tests/file_errors` | `config::read`, `project::find` | `Language` (P), `ForgeChecks::checks` (C) for `urepo check` | `file_errors` 15 (`P3`). `contract` 9 (`P3`): `needs_unknown_project`, `without_not_a_link`, `needs_cycle`, `project_matches_no_project`, `urepo_toml_below_root`, `list_folded_workspaces`, `list_engine`, `list_json`, `list_a_json`. `failures` 4 (`P3`): `a_lockfile_of_an_unknown_form_reruns_every_project_of_it`, `a_change_to_the_root_lockfile_reruns_only_the_projects_that_use_the_package`, `the_sites_fixture_has_four_crates_five_sites_and_two_packages`, `the_large_fixture_names_two_folders_of_one_name_by_their_paths` | `file_errors/cases`: `after-cycle`, `check-task-twice`, `deploy-extension-unknown`, `environment-twice`, `lang-unknown`, `old-ambient`, `old-apply`, `old-cache-false`, `old-depends`, `old-local`, `old-pass`, `old-release`, `old-store`, `old-workspace`, `unknown-tool`, `needs-unknown-project`, `without-not-a-link`, `needs-cycle`, `project-matches-no-project`, `urepo-toml-below-root`. `contract/golden`: `list-folded-workspaces`, `list-engine`, `list-json`, `list-a-json` | None |
| T1 | DESIGN "Tasks", "When a task runs again", "Check tasks and other tasks", "Variables", `urepo run`; `design/facts/languages.md` | `crates/core/src/task/{change,run}`, `crates/core/src/git`, `crates/cli/src/run.rs` | `Keys` for `Change`, `Tasks` for `Runner`, `History` for `git::Repository` | `Tools` (L), `Ports` (S) | `contract` 3 (`T1`): `check_summary_with_shards`, `run_passed_on_a_retry`, `run_failed_json`. `failures` 2 (`T1`): `a_shallow_clone_runs_every_check_task_and_says_why`, `two_runs_at_the_same_time_run_each_task_one_time` | `check-summary-with-shards`, `run-passed-on-a-retry`, `run-failed-json` | None |
| T2 | DESIGN "The cache"; `design/facts/github.md` | `crates/core/src/task/cache` | `Results` for `Cache`, `Bucket` | `ForgeDeploys::job` (D), so only a job on `main` writes | `contract` 1 (`T2`): `run_cache_does_not_answer`. `failures` 1 (`T2`): `a_bucket_that_does_not_answer_runs_the_tasks_and_warns_one_time` | `run-cache-does-not-answer` | None |
| D1 | DESIGN "Deploy", "Where the record lives"; `design/facts/github.md` | `crates/ext/forge-github/src/deploy`, `crates/ext/forge-github/tests/golden/deploy.yml`, `crates/cli/tests/support/forge/deploy.rs` | `ForgeDeploys` for `GitHub`, with the login of a person and the registry | None | None. Its own unit tests. It adds the approval of a deploy to `support/forge/deploy.rs` | `crates/ext/forge-github/tests/golden/deploy.yml` | None |
| D2 | DESIGN "Deploys", `urepo deploy`, "In the file" of "Write an extension" | `crates/core/src/deploy`, `crates/cli/src/deploy.rs` | `Builds` for `Local`, `Deployer`, and `Deploy` for the commands of `[project.<name>.deploy]` and `[deploy.<name>]` | `Tasks`, `Bucket`, `History` (T), `ForgeChecks::marks` (C), `ForgeDeploys` (D1), `Deploy` with `preview` (D3) | `contract` 9 (`D2`): `deploy_refused_verify_failed`, `deploy_waits_for_approval`, `deploy_approve`, `deploy_approve_refused`, `deploy_force`, `deploy_rollback`, `deploy_run_failed`, `deploy_json`, `deploy_request_json`. `failures` 2 (`D2`): `a_failed_verify_closes_the_next_environment`, `an_approval_from_a_person_who_is_not_named_is_refused` | `deploy-refused-verify-failed`, `deploy-waits-for-approval`, `deploy-approve`, `deploy-approve-refused`, `deploy-force`, `deploy-rollback`, `deploy-run-failed`, `deploy-json`, `deploy-request-json` | None |
| D3 | DESIGN "Say how a project is deployed"; `design/facts/railway.md`, `design/facts/cloudflare-builds-pulumi.md` | `crates/ext/deploy-railway` (E4), `crates/ext/deploy-wrangler` (E5), `crates/ext/deploy-pulumi` (E6) | `Deploy` for `Railway`, `Wrangler`, and `Pulumi` | `Tasks` (T) for the `build` task | `contract` 3 (`D3/E4`): `deploy_after_change_to_a_and_d`, `deploy_a_to_qa_and_prod`, `deploy_b_to_qa`. E5 and E6: their own unit tests | `deploy-after-change-to-a-and-d`, `deploy-a-to-qa-and-prod`, `deploy-b-to-qa` | None |
| C1 | DESIGN "Checks", `urepo init`; `design/facts/github.md` | `crates/ext/forge-github/src/check`, `crates/ext/forge-github/tests/golden/check.yml`, `crates/cli/src/init.rs`, `crates/cli/tests/support/forge/check.rs` | `ForgeChecks` for `GitHub` | `project::find` (P), `config::read` (P), and the JSON of `urepo run --dry-run` and `urepo list`, with `workspace` and `shard` (T, P) | `contract` 4 (`C1`): `init_new_repository`, `init_update`, `init_writes_the_deploy_workflow`, `init_json`. `failures` 2 (`C1`): `a_job_that_is_cancelled_or_never_starts_fails_the_required_check`, `a_pull_request_from_a_fork_gets_no_secret_and_writes_nothing` | `init-new-repository`, `init-update`, `init-writes-the-deploy-workflow`, `init-json`, and `crates/ext/forge-github/tests/golden/check.yml` | None |
| L1 | DESIGN "Tools", `urepo install`; `design/facts/tools-path.md` | `crates/core/src/tool`, `crates/cli/src/install.rs`, `crates/cli/tests/support/stand_ins/tools.rs` | `Tools` for `Shell`, and `install::as_tool` | None | `contract` 4 (`L1`): `install`, `install_new_pin`, `install_lock_behind_in_ci`, `install_json` | `install`, `install-new-pin`, `install-lock-behind-in-ci`, `install-json` | None |
| L2 | DESIGN "Tools"; `design/facts/tools-path.md` | `install.sh`, `install.ps1` | None | None | None. Its own tests | None | None |
| S1 | DESIGN "Local services", `urepo up` and `urepo down` | `crates/core/src/service`, `crates/ext/services-compose`, `crates/cli/src/up.rs`, `crates/cli/src/down.rs` | `Ports`, `Services` for `Compose` | None | `contract` 5 (`S1`): `up_a`, `up_two_worktrees`, `down`, `up_json`, `down_json`. `failures` 1 (`S1`): `two_worktrees_that_start_at_one_moment_get_their_own_ports` | `up-a`, `up-two-worktrees`, `down`, `up-json`, `down-json` | None |
| X1 | DESIGN "Write an extension" | `crates/core/src/extension`, `crates/api/src/extension`, `crates/api/tests` | `Language` for `[lang.<name>]`, and `Language` and `Deploy` for programs | `Language` and `Deploy` of the extensions that ship | None yet. Its tests ask a program in JSON | `crates/api/tests/golden` | The call of `extension::load` in `crates/cli/src/repository.rs`, to give it `sys` and `root` for programs. No other first step edits that file |

### Notes for each step

The brief of a step carries its notes. Each one comes from the fourth or the fifth review of Phase 0.

| Step | Notes |
| --- | --- |
| P1 | Add no field to the structs of `language.rs`. A new field edits `crates/api/tests/questions.rs` (X1, same wave), a golden file of the lead, and the extensions of P2. Set no `together` on a task: the integration step does that, after T1 runs it. The `test` task reads `UREPO_SHARD`. Its "Done when" has no test of the command line, so its unit tests hold each part |
| P2 | Only E2 edits `crates/api/src/language.rs`, for "cannot split", as a method of `Language` with a default body, and not as a field of `FoundTask`, which would edit the `lib.rs` of E3. The stand-ins of Yarn and Bun are E3's, in `stand_ins/js.rs`. Yarn and Bun need their own unit tests, and "cannot split" needs one outside `run_shards_cannot_split` |
| P3 | Ask the lead for the words of "one build for each environment". The `failures` tests on `sites` run cargo tasks with no `together`, so they pass after P1 and P2. "A project that is renamed or deleted leaves nothing behind" and "an answer is kept until a file changes" need their own tests. The tests of `urepo check` are integration tests. Ask the lead for the words and the golden file of "one build for each environment" in `urepo list` |
| T1 | Build `inputs`, and compare its names exactly, as `keys.rs` compares outputs. "The log of each task is kept" lives in a folder of `task/run`. A row that fails before it runs shows no reason, and `--dry-run` shows it as `would fail` with exit status 1. Write tests for the merge queue, `--watch`, `--all`, the words after `--`, and the kept logs |
| T2 | Give `task/cache` an opener of the bucket that D2 can call. A restore reads each kept file whole before it writes it: stream it, and hash it while it streams (fifth review, 407). An entry made on a disk that keeps case can hold two names that one folded name stands for; such an entry counts as damaged today. The record in `machine/written` is per path of the root, so a second path to one clone blocks its first restore. D2 adds to `Bucket` only by the rule of the contract, after T2 merges. Write tests for a cache that trims itself, for a download only when a file is needed, and for "only `main` writes" |
| D1 | Put `person` and the registry in `crates/api/src/forge/deploy.rs`. A new field of `DeployRecord` or `Job` edits the files of D2: tell D2. Test the `finish` job and the time limit on the parsed YAML. The record that a rule reads is the artifact `urepo-deploys-*` of a run of `deploy.yml` on `main`, which `UREPO_DEPLOYS` of the deploy job holds; a GitHub deployment and its statuses only name that run and show the deploy to people. The deploys of one environment take turns in the queue `deploy-<environment>` |
| D2 | Run `verify` of `[project.<name>.deploy]` in `deploy/step.rs`. `whole` in `step.rs` reads all of the history of `main` on each deploy: read only the commits after the last deploy. Build against `Bucket` with a stand-in until T2 merges. Test the digest, the build one back, the kept files in the bucket, `{context}` as its own folder, a deploy that is never cancelled halfway, and one build for each environment. Wire `Deploy::preview` into `--dry-run` |
| D3 | E5 answers `Deploy::preview` with `wrangler deploy --dry-run`, and E6 with `pulumi preview`, each in its own extension. E4, E5, and E6 each edit only their own extension and their own file of `stand_ins/`. E4 tests that it waits until Railway reports the deploy healthy, and `service` of the file. E5 tests a build that names the environment. E6 has no unit test yet: write them from zero |
| C1 | The plan job restores the results of `main` before `urepo run --dry-run`. A task that would fail before it runs does not fail the plan job: its project gets no job and a failed mark, the other projects run, and `result` fails. A plan that urepo cannot make fails the plan job. A job runs `urepo run` with its tasks and `UREPO_SHARD`, and a shard job runs one task with its shard. Each run job saves the results under `urepo-<os>-<project>@<sha>` for each deployed project, which `deploy/put-back.yml` restores |
| L1 | Keep each field of `Programs` and `Pinned`: `keys.rs` (T1) reads `path`, `shell`, and `pinned`. Ask the lead how a known tool takes a local archive in tests; `tool_not_in_the_lock` waits for that answer as an integration test. `as_tool` runs urepo as a tool only for a name of an entry of `~/.urepo/bin`, so a renamed binary runs as urepo. Test that a name of `~/.urepo/bin` steps aside outside a repository. Say in the report what holds on Windows. Serve the archives of the tests from a local file through `install_in`. Test that a tool installs the first time a task needs it |
| L2 | `tools/install-test.sh` runs `install.sh` against made-up releases with a temporary `HOME`. CI parses `install.ps1` on Windows. `tools/set-version.sh` sets the version that a tag must match |
| S1 | Write tests for `with`, for `up` that follows the logs, and for `status`. `service::open` keeps its unused parameter `_checkout` on purpose |
| X1 | Test a program that answers in JSON. The deploy commands of the file are D2's, so X1 has no end to end deploy test |
| Integrator | The half of `crates/sys/src/real/below.rs` for Windows is read and not compiled here. Run `cargo check --target x86_64-pc-windows-msvc -p urepo-sys` on a Windows runner or with an MSVC toolchain: on macOS it stops in the build script of `aws-lc-sys`, through `reqwest`, which needs a C compiler for Windows. On Windows each name is checked without following a link, then used by path, so the check is not atomic there |

### The files of the first steps

The first step of each track starts at the same time as the others: P1, T1, D1, C1, L1, S1, and X1. This table lists each file that the "Done when" of each one makes it edit, read from the code at the end of Phase 0. No file is in two rows. Outside the table stay the additive rule of section 1, and the three kinds of file that go through the integrator: the `Cargo.toml` files and `Cargo.lock`, `crates/sys`, and `crates/core/src/files.rs` with `crates/core/src/output.rs`.

| Step | The files that it edits |
| --- | --- |
| P1 | `crates/ext/lang-rust-cargo/src/*`, `crates/api/src/language.rs` when it adds a field, and the `cargo` and `cargo-nextest` lines of `crates/cli/tests/support/stand_ins/projects.rs` |
| T1 | `crates/core/src/task/change/*`, `crates/core/src/task/run/*`, `crates/core/src/task/{mod,tests}.rs`, `crates/core/src/git/*`, `crates/api/src/task/*`, `crates/cli/src/run.rs`, `crates/cli/tests/contract/tasks.rs`, `crates/cli/tests/failures/tasks.rs`, `crates/cli/tests/support/stand_ins/tasks.rs` |
| D1 | `crates/ext/forge-github/src/deploy/*`, `crates/ext/forge-github/tests/golden/deploy.yml`, `crates/api/src/forge/deploy.rs`, `crates/cli/tests/support/forge/deploy.rs` |
| C1 | `crates/ext/forge-github/src/check/*`, `crates/ext/forge-github/tests/golden/check.yml`, `crates/api/src/forge/check.rs`, `crates/cli/src/init.rs`, `crates/cli/tests/contract/checks.rs`, `crates/cli/tests/failures/checks.rs`, `crates/cli/tests/support/forge/check.rs` |
| L1 | `crates/core/src/tool/*`, `crates/api/src/tool.rs`, `crates/cli/src/install.rs`, `crates/cli/tests/contract/tools.rs`, `crates/cli/tests/support/stand_ins/tools.rs` |
| S1 | `crates/core/src/service/*`, `crates/ext/services-compose/src/*`, `crates/api/src/service.rs`, `crates/cli/src/up.rs`, `crates/cli/src/down.rs`, `crates/cli/tests/contract/services.rs`, `crates/cli/tests/failures/services.rs`, `crates/cli/tests/support/stand_ins/services.rs` |
| X1 | `crates/core/src/extension/*`, `crates/api/src/extension/*`, `crates/api/tests/*`, and the one call of `extension::load` in `crates/cli/src/repository.rs` |

How each seam keeps a step in its own files:

- T1 and L1: the key of a task asks `Tools::programs` for every program that the task reads, with `Programs::shell` for the programs of the shell. `task/change/keys.rs` asks nothing else, so L1 changes `tool/` alone.
- L1 and the integrator: `crates/cli/src/lib.rs` asks `install::as_tool` before it reads the command line, so L1 fills its own `install.rs`. `install_in` lives in `stand_ins/tools.rs`.
- P1 and T1: P1 sets no `together`, and T1 runs it. The integration step makes the Cargo extension set it.
- C1, T1, and P3: the JSON of `urepo run --dry-run` and of `urepo list` has `workspace` and `shard` now, with their golden files.
- D1 and C1: each side implements its trait in its own `mod.rs`, and `crates/ext/forge-github/src/lib.rs` does not change. C1 calls `deploy::file` and does not edit it.
- S1 and T1: the runner asks `Ports`. A task with `services = true` is an integration step.
- X1 and D2: the deploy commands of the file are D2's, in `deploy/step.rs`. X1 runs programs only.

### The tests of the integration step

| Target | Count | Tests | Needs |
| --- | --- | --- | --- |
| `contract` | 7 | `check_ok`, `check_workflow_behind`, `check_problems`, `check_json` | P3, C1, and L1 |
|  |  | `tool_not_in_the_lock` | L1. It calls the made-up `node` of the acme tests through `~/.urepo/bin` |
|  |  | `run_shards_cannot_split` | T1 and P2 |
|  |  | `deploy_build_is_gone` | D2 and T1 |
| `failures` | 3 | `a_manifest_that_cannot_be_read_fails_only_its_project` | P3 and T1 |
|  |  | `a_build_that_is_gone_is_made_again_from_its_commit` | D2 and T1 |
|  |  | `the_crates_of_a_workspace_run_their_tests_with_one_command` | P1 and T1 |
| `acceptance` | 1 | `a_and_b_go_from_a_change_to_a_deploy` | D3/E4 |

Their golden files: `check-ok`, `check-workflow-behind`, `check-problems`, `check-json`, `tool-not-in-the-lock`, `run-shards-cannot-split`, and `deploy-build-is-gone`.

Every test of every step is on. No test is ignored.

## 4. How the tests run

```text
cargo test --workspace --locked                         every test that is on
cargo test -p urepo-cli --test acceptance               the example of the design
cargo test -p urepo-cli --test contract                 contract C3, and the C2 errors that need projects
cargo test -p urepo-cli --test failures                 contract C4
cargo test -p urepo-core --test file_errors             contract C2
cargo test -p urepo-api --test questions                the JSON of each question and answer
cargo test -p urepo-cli --test contract -- --ignored <name>   one test that waits for a step
tools/ignored-that-pass.sh                              each ignored test that passes
```

`tools/ignored-that-pass.sh` runs every ignored test, lists each one that passes, and exits with 1 when it lists one. A step runs it before it pushes. An ignored test that passes has its ignore removed in the same step.

The tests of `crates/cli/tests` run only on Unix. Each one makes a git repository in a temporary folder, starts the built `urepo` with an empty environment, and serves a simulated GitHub on a local port. They call no real host. Each test installs made-up tools and extension programs from local archives, which `[tool.<name>]` names.

A test of a generated workflow reads the workflow as GitHub reads it, as YAML, and holds its structure: the jobs, `needs`, `if`, `permissions`, `environment`, and `concurrency`. Where it can, it runs a step as a runner does, such as the script of the job `result` for each result of the jobs that it needs. It never holds the words of the file. A scratch edit of the generator makes such a test fail.

A golden file is compared like this:

- A line that starts with `$ ` is a command. The lines after it are what it prints: standard output, then standard error.
- Each time, such as `3s` or `1m4s`, becomes `#s` on both sides. The digits after `localhost:` become `#`. The version of urepo becomes `<version>`.
- Each commit has the name that the design gives it, such as `8d2c7f0`. The test maps each real commit id to that name, and each name in a command to the real id.
- A file whose name ends in `-json` is compared as a JSON value, with each number at the key `seconds` as 0.
- The test checks the exit status: 0 when the command did what was asked, 1 for a refusal, a failed task or deploy, or `urepo check` with problems, and 2 for a wrong command line or a file that breaks a rule.

`crates/cli/tests/contract/README.md` lists the golden files, and the fixed phrases that every output uses. `crates/core/tests/file_errors/README.md` lists every key of `urepo.toml`. The unit tests of the core run on the simulator of `urepo-sys`, with `sim::check` over many seeds.

## 5. The stand-ins and the simulated forge

`crates/cli/tests/support/mod.rs` is the one support module of the three test targets. Each target includes it with `#[path = "../support/mod.rs"] mod support;`. It holds `Repo`: a git repository from `examples/acme` or from a fixture of `crates/cli/tests/fixtures`, with its own home, and a folder `bin` that comes first on `PATH`. `urepo`, `deploy_job`, and `check_job` run the built `urepo` as a laptop, as the deploy job on `main`, and as a job of the check.

`crates/cli/tests/support/stand_ins/` holds the stand-in programs, one file for each track: `projects.rs` (`uv`, `python`, `pytest`, `node`, `npm`, `npx`, `pnpm`, `cargo`, `cargo-nextest`), `tasks.rs` (`sh-task`), `deploys.rs` (`wrangler`, `railway`, `pulumi`, `docker`, `gh`), `tools.rs`, and `services.rs`. Each file gives `PROGRAMS`, `FAILURES`, the line that a command prints when it fails, and its behaviour as shell. `mod.rs` joins them. A program can be in the list of two tracks, such as `docker`, and each track gives the behaviour of its own commands.

- Each program writes a line to `calls.log` when it starts, and one that starts with `done` when it ends. `calls` and `calls_of` read them.
- Flags for each folder: `fail`, `flaky`, `slow`, `hang`, and `heal`. A program that fails prints the line of `FAILURES` for its command, or else the failure of a test.
- `uv sync` makes `.venv`. An npm or pnpm install makes `node_modules`. `npm run build` copies `index.html` to `dist`. `wrangler deploy` logs the page that it sends. `gh api user` prints the login that `login` sets.

`crates/cli/tests/support/forge/` is the simulated GitHub. `mod.rs` serves it and sends each call to the file of its side. `check.rs` keeps the check runs and their marks, answers `GET /actions/runs` and the artifact `urepo-marks`, and gives `mark`, `mark_states`, and `mark_on`. `deploy.rs` keeps deployments of any state and payload, requests, and the branch rules of each environment. It answers `GET` and `POST` of deployments and their statuses, the branch policies of an environment, the protection of `main`, and `POST /dispatches`, and gives `deployed`, `deployment`, `open`, `unprotect_main`, `deployments`, `dispatches`, `requests`, and `requested_commit`.

To extend them, a step adds what it needs to the files of its track and to nothing else: a program and its behaviour to its file of `stand_ins/`, and a call of the forge to its file of `forge/`. D1 adds the approval of a deploy to `forge/deploy.rs` this way.

The unit tests of `urepo-forge-github` have their own simulated GitHub in `crates/ext/forge-github/src/tests.rs`, which answers through the simulator of `urepo-sys`.

## 6. Choices that hold where the design is silent

- `--dry-run` of a deploy prints `c@qa can go from 8d2c7f0 to 3e1f0c2, which dev runs.`, or the rule that holds it, as an error. The deploy job prints the sentence with `Deployed.` in place of `Requested.`.
- `urepo deploy all@<environment>` prints a sentence for each deploy that went, then on standard error the error of each project that did not go, and `b@dev waits, because a@dev did not go.` for each project that needs it, and exits with 1. With nothing behind, it prints `No project is behind in <environment>.` and exits with 0.
- While the check of the newest commit of `main` left no marks, `all@<first environment>` keeps what the environment runs, prints `c@dev waits, because the check of 3e1f0c2 on main has not passed yet.` on standard error, and exits with 0.
- A deploy adds itself to the record of the forge as running, then waits while an older deploy of that project to that environment runs, for at most 60 minutes. The forge gives each deploy a larger id than the one before, so the older one goes first.
- A commit of `main` changes a project when it changes a file in its folder, a root file of its workspace, or what `urepo.toml` says about that project.
- The deploy workflow has one job for each environment, in order, each in the GitHub environment of the same name. After each check of `main` that passed, the job of the first environment runs `urepo deploy all@<first environment>`. The job of a later environment with `auto` runs after the job before it, in the same run, and runs `urepo deploy <project>@<environment> --commit <commit>` for each deploy that the job before made. No job sends a request, and no job can write the contents of the repository. The concurrency group of a job is `deploy-<project>-<environment>`, with `cancel-in-progress: false` and `queue: max`, so a request that waits is never cancelled.
- The forge says where urepo runs, as a `Job`. A deploy job is a job of the deploy workflow of `main`: on GitHub, `GITHUB_ACTIONS` is `true`, `GITHUB_REF` is `refs/heads/main`, `GITHUB_WORKFLOW_REF` ends with `@refs/heads/main`, and `GITHUB_EVENT_NAME` is an event of the deploy workflow. A job of the forge for another branch is refused: `c@qa cannot take 3e1f0c2 from the branch feature: only main deploys`. On a laptop, and in another job on `main`, `urepo deploy` asks `only_main` before it sends a request, and refuses when the forge says no or does not answer.
- A deploy installs the dependencies of the workspace of its project before `build` and `run`, as a task does. A deploy that waited for the deploy before it does nothing when the environment already runs the build.
- When several things that a task reads change, the reason names the first one: a file of the project, a root file, the command, another key, a tool, a variable, a project that it needs, and a task that it waits for. Among files, the first by path comes first.
- `from` of a task: the language for its default tasks (`python`), the manifest for scripts (`c/package.json`), and `urepo.toml` for a task that the file changes in any key.
- `urepo list` shows the check tasks in the order of `[check]`, then the other tasks by name. `urepo run` shows the tasks that ran, failed, or were skipped in the order of the run, then the cached tasks by name.
- A time is whole seconds, such as `3s`, or `1m4s`. A task that ran shows at least `1s`.
- The root of a repository is the highest folder with a `urepo.toml`, from the folder of the command up to the top of its git repository. The root is a project only when a language finds a manifest with tasks there, and it has the name of the repository, from `name`. A folder project with that name is an error of every command.
- The npm `build` script writes `dist`. A repository whose build writes another folder sets `outputs` in the file. `npm ci` installs a workspace with a `package-lock.json`, and `npm install` one without.
- uv: a requirement of `dependencies`, of `optional-dependencies`, of `[dependency-groups]`, or of `dev-dependencies` links to a workspace or path source. npm: a root `package.json` with `workspaces` is no project.
- A failed install of a workspace fails the first task of that workspace with the end of its output, and skips the others.
- One function, `output::check` in `crates/core/src/output.rs`, holds the rule of outputs for the file, the projects, the plan, the run, the save, and the restore. It splits an output into names, removes `.` and empty names, and refuses `..` and an absolute path. It refuses `.git`, `urepo.toml`, and `urepo.lock` at any depth, the files that the languages read (`Workspace::files` and `Workspace::stub`), and a path in a submodule or in another git repository. It compares the result with the folders of projects, tracked files, read files, and other outputs with no regard to case and in Unicode form C. On the disk, it checks each name on the way from the root without following a link, and refuses a name that differs from the output only in case or form. What a task reads compares names exactly.
- A symbolic link on the way, or a tracked file in an output, fails the task before it runs and after it ran, also for `--dry-run`. Such a row shows no reason, because its error says what holds it. A link in an output is kept and put back as a link. A link in an output that points out of it fails the task, and its result is not kept. Two tasks of one project that write one output, or one inside the other, are an error of every command.
- Before a cached task runs, urepo lists the files of its outputs, with their hash and the time that each last changed. After the run, passed or failed, the record of the task in `machine/written` holds each file that is new or changed since the list, and each that the record held with the same content. A save keeps only the files of the record. A restore writes only when each file in the outputs is in the record with its content; else nothing is written, and the task runs with `<file> is not from this task`. A missing or damaged record, or one of another task, holds nothing. The record is per path of the root and per clone: urepo writes a random name for the clone in the file `urepo-clone` of its git folder, so a new clone at the path of an old one starts with no record. While a restore writes, the record holds both pieces of each path. A restore checks the hash of each kept file before it writes it. The save and the restore read and write through `look_below`, `put_below`, `create_below`, and `remove_below` of `urepo-sys`, which follow no link. Just before a restore removes or replaces a file, it checks that the file is still what its walk found, and it puts a file where the walk found nothing with `create_below`, which never replaces what is there.
- A cell of `urepo deploy` that the forge cannot answer shows `unknown`. Its error goes to standard error, and the command exits with 1.
- A GitHub deployment that GitHub makes `inactive` ran, so it counts for rule 2.
- Each command refuses an option that its help does not list. Each `--json` prints the view that the text prints, with every column of the text.
- The JSON of `urepo run --dry-run` and of `urepo list` also gives, for each task or project, the `workspace` of its project, and for each task its `shard`, such as `"1/2"`, or `null`. C1 plans the jobs of the check workflow from that JSON: one job for each workspace that has work, and one more for each shard.

## Left to do: projects and list

- Task order: `^build` and `^test` follow only links whose `only_tests` is false (tasks, `task/run/order.rs` `waits_of`).
- uv extension: a root with `package = false` gives no tasks, so the core drops it (languages).
- `urepo up` does not take the name of a folded row.
- Dry run speed: `task/change/keys.rs` reads and hashes each file once for each task; keep one hash for each path (tasks).

## Left to do: deploys

- DEPLOY2-8: the job of `all@env` refuses a commit newer than the request, but a deploy to the environment before that finished between the request and the job can still go; the request needs the commit of each project (forge payload).
- DEPLOY2-16: a Railway failure loses its first line (the status) in `failure()`.
- DEPLOY2-13: `urepo list` shows no deploy for a project with its own commands (`cli/src/list.rs`).
- DEPLOY2-14: the bucket keeps every build; only this machine trims its builds by age.
- CODE2-10: two deploys of one environment rely on the queue of the forge; no test in the simulator.
- CODE2-36: names outside the design in `core/src/deploy` (`Live`, `Why`, `Using`, `By`, `Ready`, `Commits`).
- WORDS2-22: `urepo deploy all` and `c@` get the general fix of an address.
- Design and docs sentences: see the report of the deploy fixer (tutorial between `c@qa` and `c@prod`, `already runs ..., which dev runs.`, deploy programs see only `PATH`, `HOME`, and the named secrets, `after` of a deploy table, a gone build).

## Left to do: files, cache, tools, services

- `crates/sys` dead items: `Overlay`, `Lines`, `Sys::terminal`, `Sys::read_line`, `join_paths`, `percent_decode`; `real/files.rs:70` errno 45 is macOS only.
- `task::cache::bucket` has no caller; `Unsigned::query` unused; `pub use s3::S3`.
- A deep tree (past `PATH_MAX`) in `files::below` has no real test; `files::copy` still copies by full path.
- Trim of `~/.urepo/logs` and of old tool versions in `~/.urepo/tools`.
- A non-UTF-8 link target in an output is not kept with no warning.
- A home inside the repository: the pinned urepo can still download into it before the check.
- No test that the time of a task holds its save.
- Words for the docs: `UREPO_TOOLS_URL` (mirror), `[tool.<name>].targets`, `{target}` in `url`, `urepo down` gives the ports back, two Compose files that name one service are refused.
- Simplicity pass: `tool/` and `crates/sys` cuts that the coordinator asked for.

## Left to do: languages

- npm: links to `file:`/`link:` folders that are no project or that `ignore` hides (KEYS2-3), patch files and overrides (KEYS2-2, KEYS2-12), `{passed}` in scripts, `only_tests` for `devDependencies`, saphyr in place of `tree.rs`, linear lockfile walks. A draft is in the git stash `fixlangs-npm-wip` (05e8e89), plus its new file `named.rs` outside the tree; not reviewed against the cut of Yarn and Bun.
- Remove Yarn and Bun from `lang-js-npm`; a `yarn.lock` or `bun.lock` gives one error with its fix.
- Cargo and uv lockfile closures: compute once per lockfile (300 members, 2,000 packages under 1 s), with a timing test.
- uv: a root with `package = false` is no project; `test` only when pytest is in the lock, `lint`/`format` only with ruff.
- `urepo list` shows the place `{passed}` of Cargo commands; the core should hide it.
## Left to do: tasks and the run

- `only_tests` links: `^build` and `^test` follow build links only (`task/run/order.rs`, `waits_of` and `links_of`); the field is not on a link yet.
- `urepo list <project>` shows what a task reads from outside its project (KEYS2-12); the reason of a run already names such a file.
- Failure-case rows 4 (rename or delete a project) and 9 (pull request from a fork): tests that can fail.
- A kept output file that holds a secret is not hidden; only printed output and logs are.
- A new `url` of a `[tool.<name>]` at the same version leaves the lock as it is (KEYS2-20; the fix conflicted with the new lock of urepo).
- Cuts in `task/`: one walk of files for keys, watch, and installs; one file hash (keys, install, cache); one topological sort (order, units, scheduler); fold `Asking` and `Layout`.
