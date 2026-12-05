# Tutorial

This tutorial makes `tally`, a workspace of three projects that need only `sh`. `lib` sorts a list of words, `app` counts the words, and `docs` adds the list to a page. At the end, you pin a tool and run it.

The finished workspace, without the tool, is in [`examples/tally`](../examples/tally). [`crates/old-cli/tests/suite/examples.rs`](../crates/old-cli/tests/suite/examples.rs) runs it with the real `urepo` binary.

## Install urepo

1. Run the installer. On Linux and macOS:

   ```bash
   curl -fsSL https://github.com/2xf-org/urepo/releases/latest/download/install.sh | sh
   ```

   On Windows, in PowerShell:

   ```powershell
   irm https://github.com/2xf-org/urepo/releases/latest/download/install.ps1 | iex
   ```

2. Open a new shell. The installer put `urepo` in `~/.urepo/bin` and added that folder to your `PATH`.

3. Make sure that `urepo` runs:

   ```bash
   urepo --version
   ```

## Make the workspace

1. Make an empty folder and go into it:

   ```bash
   mkdir tally && cd tally
   ```

2. Make the workspace:

   ```bash
   urepo config init
   ```

The command makes `.urepo/urepo.toml`, `.urepo/.gitignore`, and the check workflow in `.github/workflows/`. The root file `.urepo/urepo.toml` gives the name of the workspace and pins the version of urepo.

## Add a project

1. Make `lib/words.txt`, with one word on each line. Some words occur two times:

   ```text
   tally
   count
   tally
   sum
   count
   ```

2. Make `lib/urepo.toml`:

   ```toml
   # lib/urepo.toml
   [project]
   name = "lib"

   [task.build]
   description = "Sort the words and drop the repeats"
   run         = ["mkdir -p dist", "sort -u words.txt > dist/vocabulary.txt"]
   inputs      = ["words.txt"]
   outputs     = ["dist/vocabulary.txt"]
   ```

   The `[project]` table makes the folder `lib` a project. The `build` task reads `words.txt` and writes `dist/vocabulary.txt`.

3. List the tasks of the workspace:

   ```bash
   $ urepo task list
   task       state  ci      supplier  description
   lib:build  stale  cached  explicit  Sort the words and drop the repeats
   ```

## Run a task

1. Run the `build` task:

   ```bash
   $ urepo run build
   task       state  time
   lib:build  ran    11ms
   ```

2. Run it again:

   ```bash
   $ urepo run build
   task       state
   lib:build  current
   ```

On the second run, urepo calculates the same key from the commands and from `words.txt`. The store in `~/.urepo/store` has a record for that key, so urepo does not run the task.

`urepo run` is the short form of `urepo task run`. The table goes to standard output. The progress of each task goes to standard error.

## Find why a task is stale

1. Add a word to the list:

   ```bash
   echo mean >> lib/words.txt
   ```

2. Ask why `lib:build` is stale:

   ```bash
   $ urepo task why lib:build
   task    lib:build
   state   stale
   reason  no record under its key
   key     ffa1b9c

   changed  before   after
   inputs   9230ff9  2d28a84

   input file     change
   lib/words.txt  modified
   ```

3. Run the task to record the new output. Then delete the output and run the task again:

   ```bash
   urepo run build
   rm -r lib/dist
   urepo run build
   ```

The last run shows `lib:build` as `current`. urepo does not run the task. It restores `lib/dist/vocabulary.txt` from the store.

## Add projects that use lib

1. Make `app/src/report.sh`:

   ```sh
   #!/bin/sh
   set -eu
   words=$(wc -l < ../lib/dist/vocabulary.txt | tr -d ' ')
   echo "the vocabulary holds $words words"
   ```

2. Make `app/urepo.toml`:

   ```toml
   # app/urepo.toml
   [project]
   name    = "app"
   depends = ["lib"]

   [task.build]
   description = "Count the words of the library"
   run         = ["mkdir -p dist", "sh src/report.sh > dist/report.txt"]
   after       = ["^build"]
   inputs      = ["src/**"]
   outputs     = ["dist/report.txt"]

   [task.show]
   description = "Print the report"
   run         = "cat dist/report.txt"
   after       = ["build"]
   inputs      = []
   cache       = false
   ```

   `depends = ["lib"]` makes `app` depend on `lib`. `after = ["^build"]` makes `app:build` wait for the `build` task of each project in `depends`. The key of `app:build` holds the hash of the outputs of `lib:build`.

3. Make `docs/page.txt` with one line:

   ```text
   Tally counts words.
   ```

4. Make `docs/urepo.toml`. This task names the task that it waits for with its full address, `lib:build`:

   ```toml
   # docs/urepo.toml
   [project]
   name = "docs"

   [task.build]
   description = "Join the page and the vocabulary"
   run         = ["mkdir -p dist", "cat page.txt ../lib/dist/vocabulary.txt > dist/index.txt"]
   after       = ["lib:build"]
   inputs      = ["page.txt"]
   outputs     = ["dist/index.txt"]
   ```

5. Add this `test` task at the end of `lib/urepo.toml`. `after = ["build"]` names the `build` task of the same project:

   ```toml
   [task.test]
   description = "Check that the vocabulary is not empty"
   run         = "test -s dist/vocabulary.txt"
   after       = ["build"]
   inputs      = []
   ```

6. Run the `build` tasks:

   ```bash
   $ urepo run build
   task        state    time
   lib:build   current
   app:build   ran      40ms
   docs:build  ran      9ms
   ```

## See early cutoff

1. Add a word that is already in the list:

   ```bash
   echo count >> lib/words.txt
   ```

2. Run the `build` tasks again:

   ```bash
   $ urepo run build
   task        state    time
   lib:build   ran      11ms
   app:build   current
   docs:build  current
   ```

`lib:build` ran because `words.txt` changed. It wrote the same `dist/vocabulary.txt` as before. Thus the keys of `app:build` and `docs:build` did not change, and urepo did not run them. This is early cutoff.

## Run a task that has no record

1. List the tasks. The `after` column shows the tasks that each task waits for:

   ```bash
   $ urepo task list
   task        state    ci        supplier  after      description
   app:build   current  cached    explicit  lib:build  Count the words of the library
   app:show    stale    uncached  explicit  app:build  Print the report
   docs:build  current  cached    explicit  lib:build  Join the page and the vocabulary
   lib:build   current  cached    explicit             Sort the words and drop the repeats
   lib:test    stale    cached    explicit  lib:build  Check that the vocabulary is not empty
   ```

2. Run `show` in `app`:

   ```bash
   urepo run show app
   ```

   `cache = false` makes `show` run each time, and urepo records nothing for it. The tasks that `show` waits for stay `current`.

3. Give arguments to the last command of the task after `--`:

   ```bash
   urepo run show app -- ../lib/words.txt
   ```

   urepo adds the arguments to the command `cat dist/report.txt`. A run with arguments is partial, and urepo records nothing for it.

## Add a task to the workspace root

1. Make `scripts/lint.sh`:

   ```sh
   #!/bin/sh
   set -eu
   for script in scripts/*.sh; do
     if ! grep -q '^set -eu' "$script"; then
       echo "$script does not start with set -eu" >&2
       exit 1
     fi
   done
   echo "every script stops at its first error"
   ```

2. Add a `[task.lint]` table to `.urepo/urepo.toml`:

   ```toml
   # .urepo/urepo.toml
   [workspace]
   name  = "tally"
   urepo = "202612.4.3"
   roots = []

   [task.lint]
   description = "Check that every script stops at its first error"
   run         = "sh scripts/lint.sh"
   inputs      = ["scripts/**"]
   ```

   A task table in the root file makes the workspace root a project. This project has the name of the workspace, `tally`. It owns each file that no other project owns, but not the files in `.urepo/`.

3. Run the task:

   ```bash
   $ urepo run lint
   task        state  time
   tally:lint  ran    20ms
   ```

## Pin a tool

This part downloads uv, so it needs a connection to the internet.

1. Add this `[tools]` table to `.urepo/urepo.toml`, after the `[workspace]` table:

   ```toml
   [tools]
   uv = "0.10.9"
   ```

2. Lock the tool:

   ```bash
   urepo tool lock
   ```

   The command writes `.urepo/urepo.lock`. The lock holds the address and the checksum of the uv archive for each platform. Commit this file with the root file.

3. Install the tool on this machine:

   ```bash
   $ urepo install
   tool  version  outcome    url
   uv    0.10.9   installed  https://github.com/astral-sh/uv/releases/download/0.10.9/uv-aarch64-apple-darwin.tar.gz
   ```

4. Run the pinned uv:

   ```bash
   $ urepo x uv --version
   uv 0.10.9 (f675560f3 2026-03-06)
   ```

Each task of the workspace now finds this uv first on its `PATH`. The pin is also in the key of each task, so each task is stale until it runs again. To get the pinned tools in your shell, add the `urepo activate` hook to your shell profile. [Tools](concepts/tools-and-stacks.md#use-the-tools-in-your-shell) tells how.

## Preview a run and read JSON

- Add `--dry-run` to see what a command would do. The command changes no files and no records:

  ```bash
  urepo run test lib --dry-run
  ```

- Add `--json` to get the result as one JSON document on standard output:

  ```bash
  urepo run test lib --json
  ```

## Next steps

- [Workspaces and projects](concepts/workspace.md): addresses, and how urepo finds projects.
- [Tasks, keys, and the store](concepts/tasks.md): variables, secrets, and a remote store in S3.
- [Tools and stacks](concepts/tools-and-stacks.md): locked tools and Compose stacks.
- [Releases](concepts/releases.md): releases through environments on GitHub.
- [Commands](reference/cli.md): every command and flag.
