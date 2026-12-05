# Contract C3: the words on the screen

Each file in `golden/` holds one output that a person can see. `main.rs` has one test for each file. The test sets up the situation, runs the real `urepo`, and compares the output byte for byte. A test for a part that is not built yet is ignored with the step of the plan that builds it, such as `#[ignore = "S1: urepo up is not built yet"]`, or with `integration` and the steps that it needs. When the step removes the ignore, the test must pass with no change to the golden file. Each track keeps its tests in its own file: `projects.rs`, `tasks.rs`, `deploys.rs`, `checks.rs`, `tools.rs`, `services.rs`, and `file.rs` for track P. `main.rs` and `integration.rs` belong to the integrator.

## The fixed phrases

The same situation always uses the same words, in every file and in every message of the code.

| Phrase | Where it stands |
| --- | --- |
| `c@qa goes from 8d2c7f0 to 3e1f0c2, which dev runs.` | A deploy that goes. `which dev runs` names the environment before, and `which qa ran` an older build of it. The first environment has no `which` part |
| `Requested.` | The end of the sentence when a laptop asks the forge for the deploy |
| `Deployed.` | The end of the sentence when the deploy job made the environment run the build |
| `Failed.` | The end of the sentence when the deploy job ran, and `run` or `verify` failed |
| `Waiting for approval from mara.` | The end of the sentence when the request waits. The table of `urepo deploy` shows `waiting for approval` |
| `Approved by mara.`, `Forced by mara: <reason>.` | Who approved or forced a deploy, before `Requested.` or `Deployed.` |
| `c@qa can go from 8d2c7f0 to 3e1f0c2, which dev runs.` | `--dry-run` of a deploy that a rule does not hold |
| `c@qa already runs 3e1f0c2.` | A deploy of the build that the environment runs |
| `No project is behind in qa.` | `urepo deploy all@qa` when no project is behind in `qa` |
| `c@prod cannot take 3e1f0c2: <rule>` | Every refusal of a deploy, with the rule that holds it |
| `the check of c failed at 3e1f0c2` | The first rule, with `fix: correct c, and merge the fix` |
| `qa never ran it` | The second rule, with a fix that offers `--force` |
| `c@prod goes from 8d2c7f0 to 3e1f0c2, which qa never ran. Forced by mara: <reason>.` | A deploy that `--force` sends past the second rule |
| `The build of 8d2c7f0 is gone, so urepo makes it again.` | A deploy of a build whose image or kept files no machine holds |
| `856b90c is not on main` | A deploy of a commit that is not on `main`, with `fix: merge it into main, and run urepo deploy c@qa` |
| `c@qa cannot take a build: dev runs no build of c` | A deploy to a later environment before the environment before it runs a build |
| `the build of c failed:` | The heading of the end of the output of a build that failed |
| `dev takes 733625c now` | The deploy job when `dev` takes a newer commit than the one that it asked for |
| `deploys with railway, one build for each environment` | `urepo list a` of a project whose `build` names `{environment}` |
| `b@dev waits, because a@dev did not go.` | A project that waits for a project that it needs |
| `X is behind Y` | A file that must follow another file, such as `urepo.lock is behind urepo.toml` |
| `X is not a project`, `X is not a project or a task`, `a has no task X` | A name that is not there, with the close names as the fix |
| `X is not a name that you can type` | A name that breaks the rule of names of the design, with the rule in the fix |
| `X is not an option of urepo run`, `urepo init takes no words`, `--watch and --dry-run do not go together` | A command line that is wrong, with `urepo <command> --help` or the command that works as the fix |
| `<task> failed:` | The heading of the end of the output of a task or a deploy that failed |
| `<task>   would fail`, `<task> would fail:` | `--dry-run` of a task that fails before it runs, with its error under the table |
| `<task>   skipped   d:test failed` | A task that waits for a task that failed |
| `dist/notes.txt is not from this task` | The reason of a task that runs because an output holds a file that urepo did not put there for that task |
| `prices.py changed`, `needs d`, `after c:build`, `command changed`, `outputs changed`, `node 24.18.0 is new`, `tools changed`, `DATABASE_URL changed`, `python changed`, `urepo is new`, `linux-x86_64 is new`, `--all`, `first run`, `no cached result`, `runs each time` | The reason of a task that runs, one for each row of the table of reasons in the design |
| `wrote`, `updated` | A file that `init` or `install` writes for the first time, or again |
| `fix: <command or line>` | The second line of every error: the command to run, or the line to write. With `--json`, every error prints as `{"problems": [{"file", "line", "problem", "fix"}]}`, the shape of `urepo check --json` |

A name that urepo prints can be typed back: `a:test`, `c@qa`, `crates/config`, and each commit. No output uses an inside word about how the cache works: hash, blob, digest, cache key, store, or stale. `key` names a key of `urepo.toml`, and an output can use it.

## How a golden file reads

- A line that starts with `$ ` is a command. The lines after it are what the command prints, until the next command. A blank line comes before each command after the first.
- The output is standard output, then standard error.
- The test changes each time, such as `3s` or `1m4s`, to `#s`, on both sides. It changes the digits after each `localhost:` to `#`, and the version of urepo to `<version>`. The test of `run-reason-platform-is-new.txt` changes the platform of the machine to `linux-x86_64`.
- Each commit has the name that the design gives it, such as `8d2c7f0`. The test changes each real commit id to that name, and each name in a command to the real commit id.
- A file whose name ends in `-json` holds JSON after its command. The test compares the two values, not the bytes, and changes each number at the key `seconds` to 0.
- Three spaces come between two columns, everywhere, also in the help. A column is as wide as its widest cell. No line ends with a space.

The exit status of each command follows the one rule of the section "Commands" of the design.

## The files that hold the design's own words

These files copy an output block of the design.

| File | Section of the design | Change |
| --- | --- | --- |
| `help.txt` | Commands | None |
| `run-help.txt` | Commands | None |
| `list.txt` | An example, Add urepo | None |
| `list-a.txt` | `urepo list` | None |
| `run-after-change-to-c.txt` | An example, step 1 | None |
| `deploy-after-change-to-c.txt` | An example, step 1 | None |
| `deploy-c-to-qa.txt`, `deploy-c-to-prod.txt` | An example, step 2 | None |
| `run-after-change-to-a-and-d.txt` | An example, step 3 | None |
| `deploy-after-change-to-a-and-d.txt` | An example, step 3 | None |
| `deploy-a-to-qa.txt`, `deploy-a-to-prod.txt`, `deploy-after-a-to-prod.txt` | An example, step 4 | None |
| `run-after-change-to-b.txt` | An example, step 5 | None |
| `deploy-b-to-qa.txt` | An example, step 5 | None |
| `deploy-status.txt` | What is live | None |
| `run-docs-is-a-project-and-a-task.txt` | `urepo run` | None |
| `run-dry-run.txt` | `urepo run` | None |
| `run-failed.txt` | `urepo run` | None |
| `up-a.txt` | `urepo up` and `urepo down` | None |
| `init-new-repository.txt`, `init-writes-the-deploy-workflow.txt` | An example, Add urepo | None |
| `init-update.txt` | `urepo init` | None |
| `install.txt` | `urepo install` | None |
| `check-workflow-behind.txt` | `urepo check` | None |
| `check-summary-with-shards.txt` | Checks | The command `$ urepo run test` is added. The design shows the table with no command |

## The files that hold words that are not the design's

The design states or implies each of these outputs, but does not give its words. They use the phrases above.

| File | What it shows |
| --- | --- |
| `version.txt` | `urepo --version` |
| `list-help.txt`, `up-help.txt`, `down-help.txt`, `deploy-help.txt`, `init-help.txt`, `install-help.txt`, `check-help.txt` | The help of each command, in the shape of `run --help`. The examples are in the lines of the arguments, with "such as", as in `run --help` |
| `list-folded-workspaces.txt`, `list-engine.txt` | `urepo list` with folded rows, and `urepo list engine`, on the fixture `large` |
| `run-reason-command-changed.txt`, `run-reason-key-changed.txt`, `run-reason-task-it-waits-for.txt`, `run-reason-tool-is-new.txt`, `run-reason-tool-no-longer-pinned.txt`, `run-reason-variable-changed.txt`, `run-reason-first-run.txt`, `run-reason-no-cached-result.txt`, `run-reason-not-from-this-task.txt`, `run-reason-runs-each-time.txt`, `run-reason-program-changed.txt`, `run-reason-platform-is-new.txt`, `run-reason-all.txt` | Each reason of a rerun in the table of the design that the example does not show |
| `run-unknown-word.txt`, `run-unknown-project.txt`, `run-unknown-task.txt`, `run-unknown-far-from-every-name.txt` | An unknown name, with the close name in the fix |
| `run-passed-on-a-retry.txt` | A task that passed on a retry |
| `run-shards-cannot-split.txt` | A test task that cannot split |
| `run-install-failed.txt` | The install of the dependencies of a workspace fails: one failed row for the first task, with the end of the output of the install |
| `run-cache-does-not-answer.txt` | The warning when the bucket does not answer |
| `deploy-dry-run.txt`, `deploy-dry-run-held.txt` | `--dry-run` of a deploy that can go, and of one that a rule holds |
| `deploy-already-runs.txt` | A deploy of the build that the environment runs |
| `deploy-all-to-qa.txt`, `deploy-all-nothing-behind.txt` | `urepo deploy all@qa`, and the same when no project is behind |
| `deploy-refused-check-failed.txt`, `deploy-refused-check-of-a-needed-project-failed.txt` | The first rule refuses a deploy |
| `deploy-refused-environment-before-never-ran-it.txt`, `deploy-refused-verify-failed.txt` | The second rule refuses a deploy |
| `deploy-refused-environment-accepts-other-branches.txt`, `deploy-refused-request-from-a-branch.txt` | Only `main` deploys |
| `deploy-waits-for-approval.txt`, `deploy-approve.txt`, `deploy-approve-refused.txt` | A deploy that waits for approval, and its approval |
| `deploy-force.txt` | `--force` with its reason |
| `deploy-status-failed.txt`, `deploy-status-none.txt` | `failed` and `none` in the table of `urepo deploy` |
| `deploy-rollback.txt`, `deploy-build-is-gone.txt` | A rollback, and the build of an old commit that is gone |
| `deploy-run-failed.txt` | The deploy job when `run` fails, with what the `wrangler` stand-in prints |
| `up-two-worktrees.txt`, `down.txt` | `urepo up` in two worktrees, and `urepo down` |
| `down-nothing-runs.txt`, `init-nothing-behind.txt` | `urepo down` when no service runs, and `urepo init` when no file is behind |
| `install-first-time.txt` | The first `urepo install` of a repository, as the tutorial shows it |
| `install-new-pin.txt`, `install-lock-behind-in-ci.txt` | A new pin on a laptop, and the same in CI |
| `tool-not-in-the-lock.txt` | A program of a pinned tool when the lock does not have the pin |
| `check-ok.txt`, `check-problems.txt` | `urepo check` with no problem, and with three |
| `list-json.txt`, `list-a-json.txt`, `run-json.txt`, `run-dry-run-json.txt`, `run-failed-json.txt`, `up-json.txt`, `down-json.txt`, `deploy-json.txt`, `deploy-request-json.txt`, `init-json.txt`, `install-json.txt`, `check-json.txt` | The JSON of each command. Each key is a column of the text. `list-json.txt` and `run-dry-run-json.txt` also give the workspace of each project and the shard of each task, which the check workflow plans its jobs from |

## Choices where the design is silent

- `urepo`, `urepo help`, `urepo --help`, and `urepo -h` print the same help.
- `urepo up` with no project starts the services of each project below the folder, as `urepo run` does. With no services there, it refuses with 1.
- `--dry-run` is an option of `run` and `deploy` only, and `--json` of every command.
- In the table of `urepo deploy`, `failed` and `waiting for approval` take the place of `1 behind` in the cell. A cell that the forge cannot answer shows `unknown`, its error goes to standard error, and the command exits with 1.
- A warning goes to standard error, after the table.
- A lock that is behind in CI is a refusal, so `urepo install` exits with 1.
- `urepo down` prints one row for each service with `stopped`.
- The tests of `install` and `check-problems` download the real tools.
