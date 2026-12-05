# urepo

urepo turns a commit into tested and deployed projects, in a repository that holds many projects. It has a small core and extensions: the core knows what a commit changes, tests only those projects, and deploys each one through its environments.

[`design/DESIGN.md`](design/DESIGN.md) is the specification. [`design/PLAN.md`](design/PLAN.md) is the build plan. [`design/CONTRACT.md`](design/CONTRACT.md) is the contract that each step of a track builds against: the modules of `crates/api` and their tracks, the owner of each file, and the tests that each step turns on. The tree still holds code, docs, and tests of the old design. That code is being replaced: do not extend it, and do not delete it before the plan says so.

## Words

urepo uses six primitives and no other words: Project, Task, Build, Environment, Service, and Tool. A deploy is not a seventh primitive. It is one sentence: this environment should run this build. Every command, configuration key, message, type, and doc uses these words and no synonym.

An extension has the name `urepo-<point>-<name>`. There are four points: `lang`, `deploy`, `forge`, and `services`. The name says what a person writes in `urepo.toml`, so `urepo-deploy-railway` is `deploy = "railway"`.

## Packages

Each package owns one folder under `crates/`. A folder under `crates/ext/` has the name of its package without the `urepo-` prefix.

| Package | Folder | Holds |
| --- | --- | --- |
| `urepo-sys` | `crates/sys` | The only code that touches the clock, the disk, a process, or the network. The simulator |
| `urepo-api` | `crates/api` | The six primitives as types, the questions of each extension point as traits, and the seams between the folders of the core |
| `urepo-core` | `crates/core` | Everything that needs no knowledge of a language, a host, or a forge, in `project/`, `task/`, `deploy/`, `service/`, `tool/`, `config/`, `extension/`, and `git/` |
| `urepo-lang-rust-cargo` | `crates/ext/lang-rust-cargo` | Cargo workspaces, their links, and their tasks |
| `urepo-lang-python-uv` | `crates/ext/lang-python-uv` | The same for uv |
| `urepo-lang-js-npm` | `crates/ext/lang-js-npm` | The same for npm, pnpm, Yarn, and Bun |
| `urepo-deploy-railway` | `crates/ext/deploy-railway` | Builds an image, and points a Railway service at it |
| `urepo-deploy-wrangler` | `crates/ext/deploy-wrangler` | Keeps the files of a site, and deploys a Worker |
| `urepo-deploy-pulumi` | `crates/ext/deploy-pulumi` | Runs `pulumi up` on the stack of an environment |
| `urepo-forge-github` | `crates/ext/forge-github` | The check and deploy workflows, commit marks, deployments, requests, approvals, and the CI cache |
| `urepo-services-compose` | `crates/ext/services-compose` | Starts and stops Compose services |
| `urepo-cli` | `crates/cli` | The eight commands, how they read, and the list of the extensions that ship |
| `urepo-policies` | `crates/policies` | The tests that hold the rules: layers, the seam, names, words, and doc links |

The packages of the old design, `urepo-old-core`, `urepo-old-ext`, and `urepo-old-cli` in `crates/old-core`, `crates/old-ext`, and `crates/old-cli`, stay as the source to copy from until the plan removes them. Nothing new uses them.

Dependencies follow [`crates/policies/layers.toml`](crates/policies/layers.toml):

- An extension uses `urepo-api` and `urepo-sys`, and no other urepo package.
- `urepo-core` uses `urepo-api` and `urepo-sys`. It names no language, no host, and no forge.
- `urepo-cli` uses `urepo-core` and each extension that ships. It is the only package that knows which extensions ship.

## Ground rules

1. **The design is the specification.** Do not add a command, flag, key, primitive, or word. When the design is wrong or silent, stop and report it to the lead. Only the lead changes `design/`.
2. **Fail closed.** When urepo cannot know that a task is safe to skip, it runs the task. When it cannot know that a deploy is allowed, it refuses the deploy.
3. **Write only in the files that your track owns.** Add to the module of another track in `crates/api` only as the rule of the contract says. The integrator owns the shared files that `design/CONTRACT.md` lists, `AGENTS.md`, and `design/`.
4. **Build against the contract.** A package uses `urepo-api`, and nothing from the inside of a different package.
5. **Tests come with the code.** Every output has a golden file. Every rule of the cache, the scheduler, the keys, and the deploys has a simulation test over many seeds.
6. **Reuse before rewrite.** Copy the old modules and their tests into your folder. Do not delete the old code. Leave no fallback and no alias for an old name.
7. **The rules of the repository still hold.** The engineering rules below apply to every package.
8. **No inside words reach a person.** Help, output, and errors speak of the six primitives. The words of how the cache works, such as hash, blob, digest, cache key, store, and stale, stay in the code. `key` names a key of `urepo.toml`, and a person can read it.
9. **One branch for each step.** It starts from `redesign`, and rebases and pushes when its tests pass. Run `tools/ignored-that-pass.sh` before the push. Nothing goes to `main` before Phase 4.
10. **Report what is true.** End with what you built, each check that you ran with its result, and what is not done.

## Engineering rules

- Rust follows [`google-rust-style`](.claude/skills/google-rust-style/SKILL.md), including its recorded decisions. Code comments follow [`antislop-code`](.claude/skills/antislop-code/SKILL.md). Docs follow [`antislop-copywriting`](.claude/skills/antislop-copywriting/SKILL.md) and are written in ASD Simplified Technical English (ASD-STE100): one idea per sentence, at most 20 words in an instruction and 25 in a description, active voice, present tense, the imperative for instructions, simple words with one meaning, no phrasal verbs, no contractions, and no em or en dashes.
- Only `urepo-sys` reads a clock, opens a file, starts a process, opens a network connection, or draws a random number. Every other package takes `&dyn Sys`. Clippy's `disallowed_*` lists in `clippy.toml` and the tests in `crates/policies` enforce this seam.
- Concurrent work is futures polled together, never spawned tasks, so the simulator controls execution order.
- `unsafe` is forbidden. Libraries return `thiserror` errors. Only `urepo-cli` uses `anyhow`.
- Use the simplest complete implementation. Reuse existing dependencies before adding new ones. Planned work never lives in code as a placeholder.
- Docs and comments describe current behaviour. History and rationale belong in commit messages.

## Workflow

- Before handing off, run `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --locked`, `cargo test --workspace --locked`, and the manual searches in the style skill's "Reviewing or auditing code" section. Report the checks that you actually ran.

<!-- antislop:start -->
## antislop
For copy or code comments work, read `.claude/skills/antislop/SKILL.md` (core) and then the skill for the task:
- Copy & text: `.claude/skills/antislop-copywriting/SKILL.md`
- Code comments: `.claude/skills/antislop-code/SKILL.md`
Before starting, follow the core's "Two Usage Modes" section in strict order: explicit session instruction first, then global preference, then ask. A session instruction always wins. For a resolved mode, say `antislop active: <mode> (session override).` or `antislop active: <mode> (global preference).` once before presenting findings or making edits, using the actual mode and source. Acknowledging the user's request without naming the source does not replace this notice.
Only an explicit choice of antislop during or after selects a session mode. A request to review, audit, or avoid file edits does not select a mode; read the global preference in that case. Another skill's mode does not select antislop's mode.
If the mode is unresolved, ask during/after and end the response; wait for the answer before any review, planning, or concept. For read-only tasks, put the active-mode notice only at the start of the final answer, never in progress messages. For editing tasks, announce before the first edit and omit it from the final answer.
To update antislop later: download `antislop.md` again, or run `npx antislop-ai --update` if it was installed as skill folders.
<!-- antislop:end -->
