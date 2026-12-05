# Contract C3: the words on the screen

Each file in `golden/` holds one output that a person can see. `main.rs` has one test for each file. The test sets up the situation, runs the real `urepo`, and compares the output byte for byte. A test for a command that is not built yet is ignored with the workstream that builds it. When the workstream removes the ignore, the test must pass with no change to the golden file.

## How a golden file reads

- A line that starts with `$ ` is a command. The lines after it are what the command prints, until the next command. A blank line comes before each command after the first.
- The output is standard output, then standard error.
- The test changes each time, such as `3s` or `1m4s`, to `#s`, on both sides. It changes the digits after each `localhost:` to `#`, and the version of urepo to `<version>`.
- Each commit has the name that the design gives it, such as `8d2c7f0`. The test changes each real commit id to that name, and each name in a command to the real commit id.
- A file whose name ends in `-json` holds JSON after its command. The test compares the two values, not the bytes, and changes each number at the key `seconds` to 0.
- Three spaces come between two columns, everywhere, also in the help. A column is as wide as its widest cell. No line ends with a space.

## The files that hold the design's own words

These 22 files copy an output block of the design. Only the three-space rule changes them.

| File | Section of the design | Change |
| --- | --- | --- |
| `help.txt` | Commands | Three spaces after the names of the commands, not four |
| `run-help.txt` | Commands | Three spaces after `what`, not four |
| `list.txt` | An example, Add urepo | None |
| `list-a.txt` | `urepo list` | Three spaces after `task`, not four, and after the `runs` column |
| `run-after-change-to-c.txt` | An example, step 1 | None |
| `deploy-after-change-to-c.txt` | An example, step 1 | None |
| `deploy-c-to-qa-and-prod.txt` | An example, step 2 | None |
| `run-after-change-to-a-and-d.txt` | An example, step 3 | None |
| `deploy-after-change-to-a-and-d.txt` | An example, step 3 | None |
| `deploy-a-to-qa-and-prod.txt` | An example, step 4 | None |
| `run-after-change-to-b.txt` | An example, step 5 | None |
| `deploy-b-to-qa.txt` | An example, step 5 | None |
| `deploy-status.txt` | What is live | None |
| `run-docs-is-a-project-and-a-task.txt` | `urepo run` | Three spaces after `docs:` and `:docs`, not four |
| `run-dry-run.txt` | `urepo run` | None |
| `run-failed.txt` | `urepo run` | None |
| `up-a.txt` | `urepo up` and `urepo down` | None |
| `init-new-repository.txt` | An example, Add urepo | None |
| `init-update.txt` | `urepo init` | None |
| `install.txt` | `urepo install` | None |
| `check-workflow-behind.txt` | `urepo check` | None |
| `check-summary-with-shards.txt` | Checks | The command `$ urepo run test` is added. The design shows the table with no command |

## The files that hold words that are not the design's

The design states or implies each of these outputs, but does not give its words. The coordinator reviews them.

| File | What it shows |
| --- | --- |
| `version.txt` | `urepo --version` |
| `list-help.txt`, `up-help.txt`, `down-help.txt`, `deploy-help.txt`, `init-help.txt`, `install-help.txt`, `check-help.txt` | The help of each command, in the shape of `run --help`. The examples are in the lines of the arguments, with "such as", as in `run --help` |
| `list-folded-workspaces.txt`, `list-engine.txt` | `urepo list` with folded rows, and `urepo list engine`, on the fixture `large` |
| `run-reason-command-changed.txt`, `run-reason-tool-is-new.txt`, `run-reason-variable-changed.txt`, `run-reason-first-run.txt` | The reasons of a rerun that the example does not show |
| `run-unknown-word.txt`, `run-unknown-project.txt`, `run-unknown-task.txt`, `run-unknown-far-from-every-name.txt` | An unknown name, with the close name in the fix |
| `run-passed-on-a-retry.txt` | A task that passed on a retry |
| `run-shards-cannot-split.txt` | A test task that cannot split |
| `run-cache-does-not-answer.txt` | The warning when the bucket does not answer |
| `deploy-dry-run.txt`, `deploy-dry-run-held.txt` | `--dry-run` of a deploy that can go, and of one that a rule holds |
| `deploy-already-runs.txt` | A deploy of the build that the environment runs |
| `deploy-all-to-qa.txt` | `urepo deploy all@qa` |
| `deploy-refused-check-failed.txt`, `deploy-refused-check-of-a-needed-project-failed.txt` | The first rule refuses a deploy |
| `deploy-refused-environment-before-never-ran-it.txt`, `deploy-refused-verify-failed.txt` | The second rule refuses a deploy |
| `deploy-refused-environment-accepts-other-branches.txt`, `deploy-refused-request-from-a-branch.txt` | Only `main` deploys |
| `deploy-waits-for-approval.txt`, `deploy-approve.txt`, `deploy-approve-refused.txt` | A deploy that waits for approval, and its approval |
| `deploy-force.txt` | `--force` with its reason |
| `deploy-status-failed.txt`, `deploy-status-none.txt` | `failed` and `none` in the table of `urepo deploy` |
| `deploy-rollback.txt`, `deploy-build-is-gone.txt` | A rollback, and the build of an old commit that is gone |
| `deploy-run-failed.txt` | The deploy job when `run` fails |
| `up-two-worktrees.txt`, `down.txt` | `urepo up` in two worktrees, and `urepo down` |
| `install-new-pin.txt`, `install-lock-behind-in-ci.txt` | A new pin on a laptop, and the same in CI |
| `tool-not-in-the-lock.txt` | A program of a pinned tool when the lock does not have the pin |
| `check-ok.txt`, `check-problems.txt` | `urepo check` with no problem, and with three |
| `init-writes-the-deploy-workflow.txt` | `urepo init` when it writes the deploy workflow, with the two rules that GitHub must hold |
| `list-json.txt`, `list-a-json.txt`, `run-json.txt`, `run-failed-json.txt`, `up-json.txt`, `down-json.txt`, `deploy-json.txt`, `deploy-request-json.txt`, `init-json.txt`, `install-json.txt`, `check-json.txt` | The JSON of each command. Each key is a column of the text |

## Choices where the design is silent

- `urepo`, `urepo help`, `urepo --help`, and `urepo -h` print the same help.
- `urepo up` with no project starts the services of each project below the folder, as `urepo run` does.
- `--dry-run` is an option of `run` and `deploy` only, and `--json` of every command.
- A tool reruns only the tasks of its language: a new `node` reruns the tasks of `c`, and not of `d`.
- In the table of `urepo deploy`, `failed` and `waiting for approval` take the place of `1 behind` in the cell.
- A warning goes to standard error, after the table.
- Exit status: 0 when the command did what it was asked, 1 when a task, a deploy, or `urepo check` failed or a rule refused a deploy, and 2 for a usage error or a file that breaks a rule, also a lock that is behind in CI.
- `urepo down` prints one row for each service with `stopped`.
- The tests of `install` and `check-problems` download the real tools.
