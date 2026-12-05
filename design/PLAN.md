# urepo redesign

## Goal

This one command starts the whole plan and runs it to the end. Paste it into a Claude Code session on Claude Fable, opened in the folder that holds `urepo` and `2xf`. Fable coordinates, and Opus subagents do the building.

```text
/goal Rebuild urepo from its design, release it, and run 2xf on it, end to end. The repositories are in ./urepo and ./2xf.

HOW TO WORK
You are the coordinator. You plan, brief, review, and integrate. Subagents on the Opus model do the building: start every workstream, every review, and every fix as a subagent with model "opus", and give it the brief from the plan. Do not write the code of a workstream yourself.
First save the design (https://claude.ai/artifact/BbT2XazP7MPWLxTvUv2dcA) and the plan (https://claude.ai/artifact/MrEcNhBERxjdqd4dBCrTPx) in the urepo repository as design/DESIGN.md and design/PLAN.md, because subagents cannot open the links. Then follow the plan phase by phase: the facts, the working slice, and the contracts, then the three waves, hardening, 2xf, and the release.
The design is the specification. If it is wrong or silent, correct design/DESIGN.md first, then the code, and report each correction at the next gate. Do not add a command, a flag, a key, or a primitive that the design does not have.
At each gate of the plan, an Opus reviewer that did not build the work checks it against the design. Continue only when it passes. The owner set this goal, so do not wait for him. Tell him at each gate what passed.

THE GOAL IS MET WHEN ALL OF THIS IS TRUE
1. urepo is rewritten as the design says, on main of 2xf-org/urepo. The eight commands and their output match the golden files. The acme acceptance test and every failure case of the plan pass. Nothing of the old design is left: no old command, key, file form, or package.
2. The code is clean, well written, and well structured. Each package holds what the plan says and nothing else. cargo fmt --all --check, cargo clippy --workspace --all-targets --locked -- -D warnings, the docs build with warnings as errors, and cargo test --workspace --locked all pass. An Opus reviewer read every package against AGENTS.md and the style skills, and every finding is fixed.
3. The docs are rewritten from the design, in ASD-STE100: a minimalist README with one example, a tutorial, one guide for each primitive, and a reference for the commands and the file. The doc tests pass.
4. The new version is released: tagged, with a binary for each platform, the installers, and the packages published.
5. 2xf runs on it. 2xf pins the new version, and its urepo.toml is in the new form. The check workflow passes on main. Each project that is deployed (2xf.cloud, 2xf.org, 2xf.dev, 2xf.design, 2xf.fund) is live in dev, qa, and prod at a commit that the new urepo deployed, and each one answers after its deploy.
6. Local development works in 2xf: urepo run, urepo up, and urepo down work in the main checkout and in a second git worktree at the same time, on different ports, with the pinned tools on PATH in both.

PROOF
The goal is met only when your last message lists the six points, and shows for each one the command that proves it and its real output. A point without proof is not met.

LIMITS
No other repository is part of this goal. Do not weaken a security setting, and do not delete production data. In 2xf, use release candidates until Phase 4. Move one site through dev, qa, and prod before the other four. When a deploy fails two times, put 2xf back on the old version, and correct urepo first. If a point cannot be met, say which one and why, and stop.
```

Three things to know about this goal:

- **It does not stop for approval.** Claude Code checks a goal after each turn and keeps going until it is met. So an Opus reviewer checks each gate of this plan, and the owner is told what passed. To see the facts, the slice, and the contracts yourself, run it first with one more line under LIMITS: "Stop when Phase 0 is done."
- **It ships to production.** Point 5 puts five projects of 2xf in `prod` with the new urepo. Run the session in a permission mode that you are comfortable with for that.
- **It ends at 2xf.** No other repository is part of it.

## Purpose

This plan takes urepo from today's code to the design in [urepo design](https://claude.ai/artifact/BbT2XazP7MPWLxTvUv2dcA). A swarm of agents does the work. Each agent gets one step of a track from this plan: the files that it owns, the contract that it builds against, and the tests that say when it is done.

- **The design says what urepo is. This plan says who builds which part, and in what order.** When the two disagree, the design is right, and the plan is corrected.
- **One coordinator, many builders.** The coordinator is one Claude Fable session. It plans, briefs, reviews, and integrates. It starts each step as a subagent on Claude Opus, and the Opus subagents write the code. Where this plan says "the lead", it means the coordinator.
- **A working slice comes first.** Phase 0 finds the facts that are unknown today. Then it builds a thin urepo that takes one project from a change to a real deploy. The contracts are frozen from what that slice proved, and not before.
- **Phase 1 is the swarm, in seven tracks.** Each track builds one feature from top to bottom, one step after the other. The tracks run at the same time. Each step merges when its tests pass against the real parts, so the parts meet early and not at the end.
- **Subagents cannot open this document.** Before Phase 0 starts, the design and this plan are saved in the repository as `design/DESIGN.md` and `design/PLAN.md`. Those two files are what every subagent reads.
- **The last two sections are background.** They hold what the other tools do, and what to take from them.

## The target on one page

urepo turns a commit into tested and shipped projects. It has a small core, and everything that depends on a language, a host, or a forge is an extension.

| Part | What the design fixes |
| --- | --- |
| Six primitives | Project, Task, Build, Environment, Service, Tool. Each has what you declare and what urepo tracks. A deploy is one sentence: this environment should run this build |
| Eight commands | `run`, `list`, `up`, `down`, `deploy`, `init`, `install`, `check` |
| One file | `urepo.toml` holds only what a person decides. urepo finds projects, links, and tasks on every run |
| Four extension points | Language, Deploy, Forge, Services. Each extension is its own package, named `urepo-<point>-<name>` |
| What ships | `lang-rust-cargo`, `lang-python-uv`, `lang-js-npm`, `deploy-railway`, `deploy-wrangler`, `deploy-pulumi`, `forge-github`, `services-compose` |
| What is data, not an extension | The eight tools, and the shared cache in a bucket that speaks the S3 protocol |
| What stays in the core | What a commit changed, the order of tasks, what can be skipped, and the two rules of a deploy. No extension can change these |
| How it reads | One flat help. One row for each thing. A name that urepo prints can be typed back. An error names the fix. No inside words |

The acceptance test for the whole rewrite has two parts. The first is the example in the design: the repository `acme` with projects `a`, `b`, `c`, and package `d`, from a change to `c` through the deploy of `a` to a change to `b`. The second is a list of failure cases, on two more repositories that have the shape of 2xf and of a large repository. The rewrite is done when the example runs as written and each failure case ends as the design says.

## Ground rules for every agent

1. **The design is the specification.** An agent does not add a command, a flag, a key, a primitive, or a word. When the design is wrong or silent, the agent stops and reports it to the lead. Only the lead changes `design/DESIGN.md`. The lead does not wait for the owner, and reports each change at the next gate.
2. **Fail closed.** When urepo cannot know that a task is safe to skip, it runs the task. When it cannot know that a deploy is allowed, it refuses the deploy. A wrong `cached` is worse than a slow run.
3. **An agent writes only in the files that its track owns.** It adds to the module of another track in `crates/api` only as the rule of the contract says. The shared files belong to the integrator: the root `Cargo.toml`, `crates/api/src/lib.rs`, the top modules of `crates/core/src`, the shared files of `crates/cli`, `AGENTS.md`, and everything in `design/`.
4. **Build against the contract, never against the inside of a neighbour.** A package uses `urepo-api` and nothing from the inside of a different package. The layers test fails a package that does.
5. **Tests come with the code.** Every output has a golden file. Every rule of the cache, the scheduler, the keys, and the deploys has a simulation test over many seeds. A step without its tests is not done.
6. **Reuse before rewrite.** Each step names the modules of today's urepo that it carries over. Copy the code and its tests into your folder. Do not delete the old code. The integrator deletes it when nothing uses it. Leave no fallback and no alias for an old name.
7. **The rules of the repository still hold.** Only `urepo-sys` touches the clock, the disk, a process, or the network. Concurrent work is futures polled together. There is no `unsafe`. Libraries return typed errors.
8. **No inside words reach a person.** Help, output, and errors speak of the six primitives. Keys, records, hashes, and blobs stay in the code.
9. **One branch for each step.** It starts from `redesign`. It merges back when its tests pass together with the real parts that are on `redesign`. Nothing goes to `main` before Phase 4. Release candidates are tagged from `redesign`.
10. **Report what is true.** Each agent ends with what it built, each check that it ran with the result, and what is not done.

## Roadmap

The work has five phases. A phase starts only when the gate before it is passed.

*Diagram: roadmap · 5 phases, 4 gates.*

Each diamond is a gate. Phase 0 is the only phase where nothing runs in parallel. It ends with a urepo that already works for one project. So the tracks of Phase 1 add to a program that runs. They do not build parts that meet for the first time at the end.

## Code layout

Today urepo is five packages: `sys`, `core`, `ext`, `cli`, and `policies`, with about 41,000 lines of source and 29,000 lines of tests. The new urepo splits along the design: one package for the contract, one for the core, and one for each extension.

```text
crates/
├── sys/         the only code that touches the outside world
├── api/         the six primitives, and the questions of the four extension points
├── core/        project/  task/  deploy/  service/  tool/  config/  extension/  git/
├── cli/         the eight commands
├── policies/    the tests that hold the rules
└── ext/
    ├── lang-rust-cargo/
    ├── lang-python-uv/
    ├── lang-js-npm/
    ├── deploy-railway/
    ├── deploy-wrangler/
    ├── deploy-pulumi/
    ├── forge-github/
    └── services-compose/
```

Everything is under `crates/`, as it is today. The packages of the old design stay in `crates/old-core`, `crates/old-cli`, and `crates/old-ext` as the source to copy from, until the integrator deletes them. There are 13 packages: five at the top, and eight extensions. A folder under `crates/ext/` has the name of its package without the `urepo-` prefix. The folders inside `core/` follow the primitives, so a person who knows the design knows where the code is.

| Package | Folder | Holds | Comes from |
| --- | --- | --- | --- |
| `urepo-sys` | `crates/sys` | The only code that touches the clock, the disk, a process, or the network. The simulator | Kept as it is |
| `urepo-api` | `crates/api` | The six primitives as types. The questions of each extension point, as traits. The questions of Language and Deploy as JSON too. The seams between the folders of the core. Nothing else | New. Types from `core/model`, `core/extension`, `release/capabilities/forge.rs`, `stack/stack_driver.rs` |
| `urepo-core` | `crates/core` | Everything that needs no knowledge of a language, a host, or a forge | See the rows below |
|  | `core/project` | Projects and their links | `core/graph`, `core/ignore` |
|  | `core/task` | What changed, the order of tasks, and the cache with its bucket | `core/key`, `core/run`, `core/store` |
|  | `core/deploy` | Builds, environments, and the two rules. Deploys by commands from the file | `core/release` |
|  | `core/service` | The ports of each worktree | `core/stack/ports`, `core/stack/worktree.rs` |
|  | `core/tool` | The lock, the installs, the folder on `PATH`, and the eight tools as data | `core/tool` |
|  | `core/config` | `urepo.toml`, and `urepo check` | `core/config/reader.rs`, `core/config/problem.rs`, `core/check` |
|  | `core/extension` | Extensions from the file, and extensions that are programs | `ext/local.rs`, `core/extension/registry.rs` |
| `urepo-lang-rust-cargo` | `crates/ext/lang-rust-cargo` | Finds Cargo workspaces, their links, and their tasks | `ext/cargo.rs`, `ext/members.rs` |
| `urepo-lang-python-uv` | `crates/ext/lang-python-uv` | The same for uv | `ext/uv.rs` |
| `urepo-lang-js-npm` | `crates/ext/lang-js-npm` | The same for npm, pnpm, Yarn, and Bun | `ext/js.rs` |
| `urepo-deploy-railway` | `crates/ext/deploy-railway` | Builds an image, and points a Railway service at it | New |
| `urepo-deploy-wrangler` | `crates/ext/deploy-wrangler` | Keeps a site's files, and deploys a Worker | New |
| `urepo-deploy-pulumi` | `crates/ext/deploy-pulumi` | Runs `pulumi up` on the stack of an environment | `ext/pulumi.rs` |
| `urepo-forge-github` | `crates/ext/forge-github` | The check and deploy workflows, the commit marks, the deployments, requests, approvals, and the CI cache | `ext/github/`, `core/ci`, `core/init`, `core/actions` |
| `urepo-services-compose` | `crates/ext/services-compose` | Starts and stops Compose services | `ext/compose.rs`, the driver side of `core/stack` |
| `urepo-cli` | `crates/cli` | The eight commands, how they read, and the list of the extensions that ship | Rewritten. `table.rs` and `progress.rs` carry over |
| `urepo-policies` | `crates/policies` | The tests that hold the rules: layers, the seam, names, words, and doc links | Kept, with new rules |

### What is deleted

- The one `ext` package of today. `crates/ext` stays as a folder, and now holds one package for each extension.
- The command groups `task`, `stack`, `project`, `tool`, `store`, and `config`, and the commands `exec`, `activate`, `tool shell`, `task why`, `store status`, `store clean`, `stack logs`, and `stack status`.
- The five kinds of configuration file. One `urepo.toml` form replaces the root file, the project file, the extension file, and the tool file. The lock stays.
- The checks gate that reads the shared cache (`core/ci/trusted_records.rs`). A deploy reads the commit marks.
- Today's docs and examples. The docs are written again from the design.

## Phase 0: foundation

One small team does this phase, one step at a time: the coordinator, one Opus subagent for each fact, and one for the slice. It ends with a urepo that works for one project, and with four contracts that are frozen from it.

### Set the repository

1. Stop new work on today's design. `main` took one more release while this plan was written (`202612.4.7`), and each such change is thrown away by this rewrite.
2. Create the branch `redesign` from `main`. Every step branches from it.
3. Save the design and this plan as `design/DESIGN.md` and `design/PLAN.md`.
4. Rewrite `AGENTS.md` for the new urepo: the six primitives, the names of extensions, the ground rules of this plan, and the folder that each package owns.
5. Add each new package to the root `Cargo.toml` and to `crates/policies/layers.toml` as an empty package, so every agent starts from a tree that builds.

### Step 1: find the facts

Each of these is unknown today, and a step depends on it. One agent finds each answer, proves it with a command or a link, and writes it into `design/DESIGN.md`. A fact that changes the design changes it now, before code is built on it.

| Question | Needed by |
| --- | --- |
| How does CI point a Railway service at an image by its digest? Railway's docs say that `railway.toml` stops being read on 2027-01-01 | E4 |
| What does each deploy extension need to find its target, when the names in Railway, Cloudflare, or Pulumi are not the names of the project and the environment? | E4, E5, E6, K9 |
| Does a site of 2xf read a value of an environment while it builds? Such a project gets one build for each environment | E5, K5 |
| Where does a build live between the build and a later deploy, and for how long? The recommendation is the registry for an image, and the bucket for kept files | K5, E5 |
| How does a request wait for an approval in GitHub with no server, and how is a request from a branch refused? | E8, K6 |
| Can a job read and write the cache of GitHub Actions directly, and what are its size and branch limits? | E7, K4 |
| Can a workflow set one commit mark per project, and how many marks can a commit hold? | E7, K6 |
| Which folders does each language keep between CI jobs, such as `target`, `.venv`, and `node_modules`, so a job does not install and compile from zero? | E1, E2, E3, E7 |
| How does a changed entry in `Cargo.lock`, `uv.lock`, or `package-lock.json` map to the projects that use it? | E1, E2, E3, K2 |
| How does each test runner take one shard of the tests? | E1, E2, E3, K3 |
| What is the reliable way to read the members and path links of a uv workspace? | E2 |
| How does the tools folder on `PATH` work on Windows? | K7, S2 |

### Step 2: build the working slice

One Opus agent builds the thinnest urepo that is real from end to end. It is not a prototype. It is the first code of the new urepo, on `redesign`, with every package in its place.

| The slice | With |
| --- | --- |
| Finds the projects of `acme` and their links | `lang-js-npm` and `lang-python-uv`, as far as `acme` needs them |
| Knows what a commit changed, runs what is needed, and restores the rest from the local cache | `core/project` and `core/task` |
| Marks the commit, and records a deploy | `forge-github`, with the simulated forge and with GitHub |
| Builds one time, and deploys | `deploy-wrangler`, with one real deploy: the smallest site of 2xf, to `dev` only |
| Prints what the design shows | `urepo list`, `urepo run`, and `urepo deploy` |

The slice proves two things that types cannot prove. The questions of the extension points carry what the core needs. And the folders of `crates/core` fit together. After this step, each seam between two folders of the core is a trait in `crates/api`, taken from code that runs.

### Step 3: freeze the contracts

| Contract | What it is | What proves it |
| --- | --- | --- |
| C1. The interface | `crates/api`: the six primitives as types, the questions of the four extension points as traits, and the seams between the folders of the core as traits. The questions of Language and Deploy are also JSON with a version | A golden file for the JSON of each question and each answer. The slice runs on these traits |
| C2. The file | The form of `urepo.toml`, with every key in the design and no other | The `acme` file loads. Each wrong key gives an error that names the file, the line, and the fix, as a golden file |
| C3. The words on the screen | The help of the eight commands, and each output that the design shows | One golden file for each, written by hand from the design. The slice already prints three of them |
| C4. The acceptance test | `examples/acme` with the five steps of the design's example as one test. The failure cases of Phase 2 as tests. Two more repositories with the shape of 2xf and of a large repository | The tests exist. The steps that the slice covers pass, and the others fail |

The contracts live in `crates/api/tests/golden` (C1), `crates/core/tests/file_errors` (C2), `crates/cli/tests/contract` (C3), and `crates/cli/tests/acceptance`, `crates/cli/tests/failures`, and `crates/cli/tests/fixtures` (C4). The three test targets of `crates/cli` share `crates/cli/tests/support`. [`CONTRACT.md`](CONTRACT.md) is the reference of all four: the types of `crates/api`, the owner of each file, the tests that each step turns on, and how the tests run.

C3 is what keeps the swarm honest. The design shows what `urepo list`, `urepo run`, and `urepo deploy` print. Those outputs are files in the repository, and the code of Phase 1 must produce them exactly. A golden file changes only with the design.

### The layers

- An extension package uses `urepo-api` and `urepo-sys`, and no other urepo package.
- `urepo-core` uses `urepo-api` and `urepo-sys`. It names no language, no host, and no forge.
- `urepo-cli` uses `urepo-core`, and each extension that ships. It is the only place that knows which extensions ship.

The layers test in `urepo-policies` enforces this from the first day.

### Gate

An Opus reviewer that did not write the slice checks it, and C1 to C4, against the design. The gate passes when the slice takes `c` of `acme` from a change to a deploy, and one real project is deployed with it. From then on, a contract changes only through the lead, together with the design, and as the rule of the contract in Phase 1 says.

## Phase 1: tracks

Phase 1 has seven tracks. A track builds one feature from top to bottom: its modules of `crates/api`, its folder of the core, its extensions, the file of its command, and its tests. Two tracks never edit one file. Inside a track, the steps run one after the other. The tracks run at the same time. Each step is one Opus agent.

The ids K1 to K10, E1 to E9, and S2 and S4 name the parts of the steps, such as K3 in T1. "Reuses" names the code of the old design that a step copies, with its tests, from `crates/old-core`, `crates/old-cli`, and `crates/old-ext`. [`CONTRACT.md`](CONTRACT.md) gives each step its files, its traits, and its tests.

### The tracks

| Track | Steps, in order | Owns |
| --- | --- | --- |
| P. Projects | P1: E1. P2: E2 and E3 at the same time, each in its own extension. P3: K1 and K9, with `urepo list` and `urepo check` | `crates/ext/lang-*`, `crates/core/src/project`, `crates/core/src/config`, `crates/cli/src/list.rs`, `crates/cli/src/check.rs`, `crates/core/tests/file_errors`, `crates/cli/tests/fixtures` |
| T. Tasks | T1: K2 and K3. T2: K4 | `crates/core/src/task`, `crates/core/src/git`, `crates/cli/src/run.rs` |
| D. Deploys | D1: E8. D2: K5 and K6. D3: E4, E5, and E6 at the same time | `crates/core/src/deploy`, `crates/ext/forge-github/src/deploy`, `crates/ext/deploy-*`, `crates/cli/src/deploy.rs` |
| C. Checks in CI | C1: E7, with `urepo init` | `crates/ext/forge-github/src/check`, `crates/cli/src/init.rs` |
| L. Tools | L1: K7, with `urepo install`. L2: S2 | `crates/core/src/tool`, `crates/cli/src/install.rs`, `install.sh`, `install.ps1` |
| S. Services | S1: K8 and E9, with `urepo up` and `urepo down` | `crates/core/src/service`, `crates/ext/services-compose`, `crates/cli/src/up.rs`, `crates/cli/src/down.rs` |
| X. Extensions | X1: K10 | `crates/core/src/extension` |

Each track also owns its module of `crates/api`, and its own files of the tests, as [`CONTRACT.md`](CONTRACT.md) section 2 lists them.

### The steps

| Step | Parts | Reuses | Done when |
| --- | --- | --- | --- |
| P1 | E1: `lang-rust-cargo` | `crates/old-ext/src/cargo.rs`, `crates/old-ext/src/members.rs` | It finds each crate of a Cargo workspace as a project, with its links and its four tasks, on the layouts of 2xf and of the Cargo workspace of the large fixture. It names the workspace that the crates share, the locked crates that each project uses, the root files that a build needs, and the folders to keep between runs. Its `test` task takes a shard. Its tasks set no `together`: the integration step does that, after T1 runs it |
| P2 | E2: `lang-python-uv`. E3: `lang-js-npm` | `crates/old-ext/src/uv.rs`, `crates/old-ext/src/js.rs` | E2 does the same for uv workspaces and path links, on the layout of the large fixture. E3 does the same for npm, pnpm, Yarn, and Bun, and each script of `package.json` is a task. Each one names the folders that its install makes, such as `.venv` and `node_modules`. E2 says when a test task cannot split, as a question of `language` |
| P3 | K1: projects and links. K9: the file and `urepo check`. `urepo list` | `crates/old-core/src/graph`, `crates/old-core/src/ignore`, `crates/old-core/src/config/reader.rs`, `crates/old-core/src/config/problem.rs`, `crates/old-core/src/check` | The answers of the language extensions join with `needs` and `without` from the file. A manifest that cannot be read fails its own project. Two projects with one name are an error that names both folders. A project that is renamed or deleted leaves nothing behind. An answer is kept until a file that it came from changes. Every rule of contract C2 holds. `urepo check` reads only the repository, and each problem names its fix. `urepo list` folds the members of a workspace that are not deployed into one row, such as `engine (20 crates)`, and `urepo list engine` shows them. `urepo list` says when the `build` command of a project names `{environment}`, so that it has one build for each environment, with words that the lead adds to the design and to a golden file. `list` and `check` print each golden file of their tests, as text and as JSON |
| T1 | K2: what changed. K3: the run | `crates/old-core/src/key`, `crates/old-core/src/git`, `crates/old-core/src/run` | Each task has a key from its command, files, tools, variables, operating system, and processor. Each rerun has one of the reasons in the table of the design. A lockfile change touches only the projects that use the changed package, and every project of that lockfile when the extension cannot tell. The commit to compare with is right for a pull request, a merge queue, a push, and a shallow clone. On a laptop, files that git does not track yet count. The key `inputs` adds files to what a task reads, or leaves them out with a leading `!`. Order with `after` and `^`. The states `ran`, `cached`, `failed`, and `skipped`. The runner runs one process for the projects of a workspace that an extension marks with `together`, and shows one row for each project. `shards`, with the shard given to the task, `retries`, `--watch`, `--all`, and arguments after `--`. A task runs at most one time in a run, over many seeds. Two runs that start in one checkout at the same time run each task one time. A stop from the keyboard ends every task and its children. The log of each task is kept. `urepo run` prints each golden file of its tests, as text and as JSON |
| T2 | K4: the cache | `crates/old-core/src/store` | The local cache trims itself. A bucket that speaks S3 shares it with laptops, through the `Bucket` of `task`. The forge keeps it between CI runs. Only `main` writes. Files download only when something needs them. A cache that does not answer never fails a run, and a damaged entry counts as not there |
| D1 | E8: `forge-github`, deploys | `crates/old-ext/src/github`, `crates/old-core/src/actions` | It writes the deploy workflow with its form. The workflow runs only from `main`. It records each deploy as a deployment, with its state. It holds a request that waits for an approval, and takes the approval only from a named person. A deploy that hangs ends as `failed` at the time limit of its job. It uses the login of `gh`. A `finish` job ends a deploy that its job left running as `failed`, so the next deploy of that project to that environment does not wait for it. It gives the registry of a project. The simulated forge in `crates/cli/tests/support/forge/deploy.rs` answers the approval of a deploy |
| D2 | K5: builds. K6: deploys | `crates/old-core/src/release` | A build is made one time per commit. It is made one time per environment when its command names the environment. `{context}` is a folder of its own that holds the project, what it needs, the root files of its workspace, and the manifest of every other member, and not the root of the repository. A build is known by its digest. It is kept while an environment runs it, and one build back. The kept files of a build live in the bucket of `[cache]`, so `qa` and `prod` deploy from a machine that did not make the build. The two rules hold over many seeds. Two requests for one project and one environment run one after the other. `verify`, `auto`, `approve`, `--force`, and `--commit` work. A deploy is never cancelled halfway. After a `run` that fails, the environment shows `failed`, and urepo does not claim to know what it runs. `all@qa` goes in the order of the links, and one failure stops only the projects that need it. A change to `urepo.toml` changes a project only when it changes a part of the file that the project reads. `build`, `keep`, `run`, and `verify` from the file, in `[project.<name>.deploy]` and in `[deploy.<name>]`, work as a deploy extension: `deploy/step.rs` stops refusing them, and runs them. `--dry-run` of a deploy asks `Deploy::preview` of the extension, and shows its answer when it has one. `urepo deploy` prints each golden file of its tests, as text and as JSON |
| D3 | E4: `deploy-railway`. E5: `deploy-wrangler`. E6: `deploy-pulumi` | `crates/old-ext/src/pulumi.rs` | E4 builds an image from `{context}`, and records its digest. It sets the service to that digest, and waits until Railway reports the deploy healthy. It finds the service by the name of the project, or by `service` in the file, in the Railway environment of the token. E5 keeps the files of the `build` task. It deploys them to the Worker of an environment, with no second build, unless the build names the environment. E6 runs `pulumi up` on the stack of an environment, at the commit, and answers `Deploy::preview` with what `pulumi preview` prints, which D2 shows for `--dry-run`. It has no build |
| C1 | E7: `forge-github`, checks. `urepo init` | `crates/old-ext/src/github`, `crates/old-core/src/ci`, `crates/old-core/src/init` | It writes the check workflow, with one job for each workspace that has work, and one more for each shard. One required check passes only when every job passed. A job that is missing, cancelled, or skipped fails it. It marks each project on the commit, and only a run on `main` can write a mark. It keeps task results, and the kept folders of each language, between runs. A pull request from a fork gets no secret and writes nothing. The plan job reads the task results of `main`, so it starts a job only for a project that has work. `urepo init` writes `urepo.toml` and the workflows, and says how to set the rules of the forge. It prints each golden file of its tests, as text and as JSON |
| L1 | K7: tools. `urepo install` | `crates/old-core/src/tool` | A new pin updates the lock on a laptop, and fails in CI. A tool installs the first time a task needs it. The folder `~/.urepo/bin` gives the pinned program inside a repository, and steps aside outside one, on Linux, macOS, and Windows: `install::as_tool`, which the binary asks first, runs it. The `urepo` key pins urepo itself: an installed urepo of another version downloads the pinned one and runs it, from the same answer of `install::as_tool`. The eight tools are data files. A task runs with the pinned tools on its `PATH`. Its key holds the version of each pinned tool that it reads, in place of `PATH` and of the program that `PATH` gives, so the reason says `node 24.18.0 is new`: `Tools::programs` in `tool/` gives both, and the key asks only that. `urepo install` prints each golden file of its tests, as text and as JSON. The tests of `install` serve the archives of the tools from a local file |
| L2 | S2: the installers | Today's installers | It installs urepo and puts the tools folder on `PATH`, on a laptop and on a CI runner |
| S1 | K8: ports. E9: `services-compose`. `urepo up` and `urepo down` | `crates/old-core/src/stack/ports`, `crates/old-core/src/stack/worktree.rs`, `crates/old-ext/src/compose.rs` | A worktree claims a block of ports and keeps it. Two worktrees never get the same block, also when both start at the same time. `up`, `down`, and `status` work for the Compose files of the selected projects, in one Compose project per worktree. `with` starts the services of a different project. `up` follows the logs of the services. `up` and `down` print each golden file of their tests, as text and as JSON |
| X1 | K10: languages from the file, and extensions as programs | `crates/old-ext/src/local.rs`, `crates/old-core/src/extension/registry.rs` | It reads `[lang.<name>]` from the file, as a language extension. It runs a program named `urepo-lang-<name>` or `urepo-deploy-<name>`, asks it in JSON, and checks the version of the answer. The runner of a program serves Language and Deploy alike. The commands of a deploy from the file are D2's |

A step is done when its "Done when" holds, each test with its tag passes with its ignore removed, and every other test passes as far as it did before the step.

### The rule of the contract

- A track adds to its own modules of `crates/api` freely.
- A track adds to the module of another track only one of two things: a new trait method with a default body that returns the typed "not built yet" error, or a new optional field with a default. It lists each such addition in its report.
- No track changes or removes what exists in the module of another track.
- A question or a field that no code uses does not exist in `crates/api`. The track that builds the part adds it.

### How a step merges

1. The step starts its own branch from `redesign`.
2. It builds, and turns on the tests of its tag.
3. When its tests pass together with the acceptance tests, it rebases on `redesign`, runs the four checks and `tools/ignored-that-pass.sh`, and pushes to `redesign`. The push is a fast forward.
4. The next step of the track starts from there.

A step that fails to rebase does not change the files of another track to fix it. It reports the conflict to the integrator.

### The integrator

One Opus agent at a time is the integrator. It owns the shared files: the root `Cargo.toml` and `Cargo.lock`, `crates/api/src/lib.rs`, `crates/api/src/common`, `crates/api/src/forge/mod.rs`, the top modules of `crates/core/src`, the shared files of `crates/cli/src`, the shared test support, `crates/policies`, `examples/acme`, `AGENTS.md`, and `design/`. [`CONTRACT.md`](CONTRACT.md) section 2 lists each one.

When all the steps are merged, the integrator does the integration step:

1. It turns on each test with the tag `integration`, and builds what joins two tracks: a project whose manifest cannot be read skips the projects that need it, `services = true` on a task, a test task that cannot split, the lock in `urepo check`, the files of an old commit for a build that is gone, and an extension program that is a pinned tool. It also does these steps, each when the steps that it needs are merged:
   - The Cargo extension marks its `test`, `build`, `lint`, and `format` tasks with `together`, so the runner starts one process for the crates of a workspace. It needs P1 and T1.
   - The acceptance test of the example, `a_and_b_go_from_a_change_to_a_deploy`, runs to its end. It needs D3/E4.
2. It keeps the policy tests: a package that breaks the layers, an extension with a wrong name, and an inside word in any golden file fail.
3. It keeps the acceptance tests: the five steps of the design's example run against the real program, with a simulated forge. Each failure case of Phase 2 is a test. The two repositories with the shape of 2xf and of a large repository are fixtures.
4. It checks that each golden file of contract C3 matches, byte for byte, and that `--json` and `--dry-run` work where the design says.
5. It deletes `crates/old-core`, `crates/old-cli`, and `crates/old-ext`.

Then S4 writes the docs:

| Step | Owns | Reuses | Done when |
| --- | --- | --- | --- |
| S4: docs | `README.md`, `docs/` | The structure of the branch `claude/docs-rewrite` | A README with the `acme` example, a tutorial that is the acceptance test in prose, one guide per primitive, and a reference for the commands and the file. The guide of `pulumi` says what no build means for a roll back. All in ASD-STE100 |

Then the review of Phase 2 starts.

### What each agent can count on

- The slice is there. A step replaces a thin part of the slice with the full part. It uses a stand-in only for a part of another track.
- What exists in `crates/api` does not change, except as the rule of the contract says.
- The lead reviews each step against the design before it merges into `redesign`.

## Phase 2: hardening

The parts are already joined. This phase proves that urepo does the right thing when something goes wrong, and removes what is left of the old design. Two reviewer agents read the result against the design, with no view of how it was built.

1. Run each failure case of the table below, on `acme` and on the two fixtures.
2. Delete everything in "What is deleted" that is still there. No old command, key, or file form stays.
3. Run the full checks: format, Clippy with warnings as errors, the docs build, and every test.
4. Correct each finding of the two reviewers, each one as its own Opus subagent.

### The failure cases

| Area | Case | urepo must |
| --- | --- | --- |
| What changed | A manifest cannot be read | Fail that project, skip each project that needs it, and run the others |
| What changed | A lockfile has a form that the extension does not know | Count the whole lockfile as an input of each project that it covers |
| What changed | CI has a shallow clone, or the commit to compare with is gone | Run every check task, and say why |
| What changed | A commit renames or deletes a project | Test each project that needed it, and keep no record of the old name |
| The run | A person stops a run while a task hangs | End every task and its children, and record nothing for them |
| The run | The bucket does not answer, or an entry is damaged | Run the task, and warn one time |
| The run | Two runs start in one checkout at the same time | Run each task at most one time |
| The check | A job is cancelled, or never starts | Fail the required check |
| The check | A pull request comes from a fork | Give it no secret, and write no mark and no cache |
| Deploys | `run` fails halfway | Show `failed`, claim nothing about what the environment runs, and deploy again on the next request |
| Deploys | `verify` fails | The same, and the next environment stays closed for that commit |
| Deploys | Two requests arrive for one project and one environment | Run them one after the other, never together |
| Deploys | A request comes from a branch, or an approval comes from a person who is not named | Refuse it, with the reason |
| Deploys | `all@qa`, and one project fails | Deploy the others, except the projects that need the failed one |
| Deploys | The build of an old commit is gone | Say so, and make it again from that commit |
| Services | Two worktrees run `urepo up` at the same moment | Give each one its own ports |

The fixture with the shape of a large repository has one Cargo workspace of 20 crates, one uv workspace, and one pnpm workspace, with files that are almost empty. The fixture with the shape of 2xf has its Cargo workspace and its five sites.

**Gate:** the `acme` example passes end to end, each failure case passes, the inside-words test passes, and nothing of the old design is left in the tree.

## Phase 3: 2xf

The new urepo is not done until 2xf runs on it, from a laptop to `prod`. Each problem found here is corrected in the core or in an extension. It is never corrected with a new option, unless the design changes first.

2xf's CI installs urepo by its pinned version. So this phase runs on release candidates. A release candidate is a version that is tagged from `redesign`, with its binaries, and is not the newest release. The packages are not published for a candidate.

| Step | It passes when |
| --- | --- |
| On a branch of 2xf, run `urepo init`, and write `urepo.toml` by hand from the 25 files of today | `urepo list` shows the projects of 2xf with their links, on one screen |
| Run every check task on a laptop | `urepo run` passes, and a second run shows every task as `cached` |
| Work in two places at one time | `urepo up` and `urepo run` work in the main checkout and in a second git worktree at the same time, on different ports, with the pinned tools on `PATH` in both |
| Open the pull request of that branch | The check passes with no path filters, and it runs only the projects that the change touches |
| Merge it, with `deploy` set on one site only | That site is built one time, and goes to `dev` by itself. Then it goes to `qa` and to `prod` with no second build, and it answers after each deploy |
| Set `deploy` on the other four sites | `2xf.cloud`, `2xf.org`, `2xf.dev`, `2xf.design`, and `2xf.fund` are live in all three environments, and each one answers after its deploy |

Measure one thing in 2xf, before and after: the time from a push to a finished check. The number goes into the pull request.

### The way back

The move of 2xf is one merge commit. The old version pin, the 25 old files, and the old workflows are in the commit before it, and the old urepo stays available for download. To go back, revert that merge.

Go back when a deploy fails two times for the same cause, or when a site does not answer after its deploy. Then correct urepo, tag a new candidate, and start the step again.

**Gate:** every row of the table passes, with the command and its output as proof.

## Phase 4: release

1. Merge `redesign` into `main` as one change.
2. Tag the release. The workflow builds a binary for each platform and publishes the packages. The new package names are claimed on crates.io in this step, and not before.
3. Pin that version in 2xf, and make sure that its check and its deploys still pass.
4. Publish the docs.

## Before the swarm starts

### Decisions for the owner

| Decision | Recommendation |
| --- | --- |
| Is the design the specification? | Yes, after one last read. The swarm cannot build well against a design that still moves |
| Does work on today's design stop? | Yes, from the day the goal starts. Every change to `main` after that is lost |
| Is this a clean break? | Yes. No old command or key keeps working. 2xf is converted by hand in Phase 3 |
| Who checks the gates? | An Opus reviewer that did not build the work. The owner is told at each gate, and can stop the goal at any time |
| Who can change the design while the goal runs? | The coordinator, with a report at the next gate. A goal cannot wait for a person |
| Does the goal run in one go? | Run it first with "Stop when Phase 0 is done". Read the facts, try the slice, and then run it whole |
| Does the goal deploy to `prod` by itself? | Yes, as the goal says. Both outside reviewers advise a person at this step. To have that, add under LIMITS: "Stop before the first deploy to prod." |

The first run matters. The facts and the slice are where the design meets the real GitHub, Railway, and Cloudflare. A gap found there costs one agent a few hours. The same gap found in Phase 1 costs seven tracks their work.

## The brief of each agent

Every agent of Phase 1 gets the same brief, filled from its step. It is short on purpose. The design and the contracts carry the detail.

```text
You build one step of urepo. Read these first, in this order:

1. AGENTS.md
2. design/DESIGN.md, the sections: <sections>
3. design/PLAN.md, "Ground rules for every agent", "The rule of the contract",
   "How a step merges", and the row <step>
4. design/CONTRACT.md, sections 1 to 4, and the row <step> in section 3

Your step: <step>, with the parts <ids>, in track <track>.
You own: <files>. Write nowhere else, except the additive edit that
         CONTRACT.md names for your step.
You build against: crates/api, design/CONTRACT.md, and the golden files
                  <paths>. Do not change them.
You start from: the branch redesign, where the slice and the merged steps run.
Reuse: <modules of today's urepo>. Copy the code and its tests into your files.
       Do not delete the old code. The integrator does that.
Done when: <the "Done when" of the row>, each test with the tag <step>
           passes with its ignore removed, every other test passes as far
           as it did before your change, and tools/ignored-that-pass.sh
           lists no test.

If the design is wrong or silent, or you need a change outside your files,
stop and report it. Do not work around it.

End with a report: what you built, each check you ran with its result, each
addition to the module of another track, and what is not done.
```

The lead keeps one list of the reports that say "the design is silent". Each one is answered in `design/DESIGN.md`, so the next agent does not ask it again.

## What the existing tools do

No tool covers the whole path for Rust, Python, and TypeScript on Railway, Cloudflare, and AWS. The lower half, which is projects, affected detection, and caching, is now a crowded field. The upper half, which is releasing one project through environments, is empty outside Kubernetes.

| Tool | Finds projects | Knows what a change affects | Shared cache | Pins tools | Local services | Releases through environments |
| --- | --- | --- | --- | --- | --- | --- |
| [Turborepo](https://turborepo.dev/docs/reference/run) | `package.json` workspaces. Cargo and uv behind experimental flags | Yes, per package | Open HTTP protocol | No | No | No |
| [Nx](https://nx.dev/docs/features/ci-features/affected) | Plugins infer projects and tasks | Yes, per task, with `--explain` | Its cloud, or a server you write | No | No | Versions and publishes. No environments |
| [moon](https://moonrepo.dev/docs/commands/ci) | You list globs. Edges from Cargo, uv, npm | Yes, per task input | Needs a Bazel-protocol cache server | Yes. Python and uv are unstable | No | No |
| [mise](https://mise.jdx.dev/tasks/workspace-graph.html) | Inferred from Cargo, uv, npm | Yes, per project, with `--affected-explain` | Experimental | Yes, with a checksum lock | Experimental | No |
| [Pants](https://www.pantsbuild.org/stable/docs/using-pants/advanced-target-selection) | Generated build files. Reads Python imports | Yes, per file | Bazel-protocol server | Python only | No | Helm and Terraform only, experimental |
| [Bazel](https://bazel.build/about/faq), Buck2 | Build files by hand | With extra tools | Bazel-protocol server | Yes | No | No. Bazel's FAQ says not to use it for deploys |
| [Kargo](https://docs.kargo.io/user-guide/core-concepts/) | No | No | No | No | No | Yes, but only on Kubernetes |
| [Garden](https://docs.garden.io/overview/what-is-garden.md) | You declare actions | Yes, by a hash per action | Its cloud | No | Kubernetes | Yes, centred on Kubernetes |
| urepo today | Inferred from Cargo, uv, npm | Yes, per task | A plain S3 bucket | Yes | Compose, per worktree | Yes, per project |

### Facts that change the plan

- **mise now does most of urepo's lower half.** Its [workspace graph](https://mise.jdx.dev/tasks/workspace-graph.html) reads Cargo, uv, and npm manifests, and `mise run --affected` runs only what changed. Its artifact cache, remote cache, and services are still marked experimental.
- **Turborepo, moon, and mise all report the same edge cases** that urepo has: a lockfile change marks everything as affected, and links between languages are missed. Reading package managers is hard for everyone.
- **Every tool stops before release.** moon's FAQ lists deployment as planned. Turborepo recommends a second tool. Nx versions and publishes, with no environments.
- **Nobody isolates local services per worktree.** The research found only project scripts, such as [Open Food Facts'](https://openfoodfacts.github.io/openfoodfacts-server/dev/how-to-run-several-worktrees/). urepo's ports for each worktree fill a real gap.
- **GitHub's required reviewers are [not available on private repositories](https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments) below Enterprise.** An approval step for `prod` has to live in your own tool.
- **Railway is [retiring `railway.toml`](https://docs.railway.com/reference/config-as-code).** Its docs say the file stops being read on 2027-01-01.
- **Tools in this space change under their users.** Nx removed its free bucket caches. moon's v2 slowed a 1,500-project repository from 20 seconds to minutes. Earthly is no longer maintained, and Skaffold is set for archival.

### How Google and Meta ship

Both build once and promote the same artifact. At Google, a package gets a hash, and labels such as `canary` and `production` [move from one package version to the next](https://sre.google/sre-book/release-engineering/). At Meta, [each service has its own pipeline](https://www.usenix.org/conference/osdi23/presentation/grubic) of build, test, and phased deploy steps, and 97% of those pipelines run with no person involved.

## What to take, and what to avoid

Each tool has a few ideas that fit a small all-in-one tool, and a few habits that made it heavy.

| From | Take | Avoid |
| --- | --- | --- |
| Turborepo | One small file. `^build` for "the same task in what I depend on". Variables that a task does not declare do not reach it | Outputs that default to nothing. Wrapper manifests for other languages |
| Nx | Show which file each inferred task came from. An `--explain` for what a change affects. Inputs named once and reused | Three layers of settings that merge. Core features that need a paid service. Plugin, executor, and generator as user words |
| moon | Tasks for a language written once, not per project. One CI command with a shard flag. `dev` and `serve` tasks stay out of CI by default | Layers, stacks, tags, tokens, and merge strategies. 30 commands |
| mise | A tool lock with checksums that CI refuses to change. Affected detection that reads which locked package changed. A service that must be ready before a task starts | 68 commands. Half the features behind an experimental flag |
| Pants | One cached run per test file. Test shards as a flag. "Changed since" on every command | A metadata file in every folder. Replacing uv and Cargo with its own resolver |
| Bazel, Buck2 | A cache addressed by content. One address form for everything. Affected sets from hashing the graph at two commits | Dependency lists written by hand. A rule language that needs its own team |
| Google, Meta, Kargo | Build once, then promote that same artifact. An environment accepts only what passed in the one before. One explicit way to skip that rule. One pipeline per project | Any of it at their size |
| Vercel, Railway, Cloudflare | A release points an environment at a build that already exists. A rollback is a release of an older build | A model that works on one host only |

urepo already has several of these: the content-addressed cache, `^build`, strict variables, one address form, and the Compose stack per worktree. The redesign keeps them and takes the rest.
