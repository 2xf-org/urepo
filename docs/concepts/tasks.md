# Tasks, keys, and the store

A task is a command of a project, such as a build, a test, or a code generator. Before urepo runs a task, it calculates a key from everything that can change the result. When the store has a record for that key, urepo restores the outputs and does not run the task.

## Where tasks come from

Tasks come from two sources:

- [Extensions](extensions.md) infer tasks from the manifests of a project.
- A `[task.<name>]` table in a `urepo.toml` declares a task.

When both sources give a task with the same name, these rules apply:

- A `[task.<name>]` table with `run` replaces the inferred task.
- A `[task.<name>]` table without `run` changes the inferred task. The keys that the table states replace the keys of the inferred task. The other keys stay.
- `[task] lint = false` removes the inferred task `lint`.

## Commands

`run` is one shell string or a list of commands. urepo runs each command with `sh -c` in the project folder, in order. The task stops at the first command that fails.

## Order with after

`after` lists the tasks that must finish before this task starts. The outputs of these tasks also go into the key of this task.

| Form | Meaning |
| --- | --- |
| `build` | The task `build` of the same project |
| `lib:build` | The task `build` of the project `lib` |
| `^build` | The task `build` of each project in `[project] depends`. urepo skips a project that has no `build` task |

## Inputs

`inputs` selects the files that go into the key. The default is `[".", "^"]`. urepo applies the patterns in order. Each pattern adds files or removes files.

| Pattern | Selects |
| --- | --- |
| `.` | The files of the project |
| `^` | The files of each project that this project depends on |
| `src/**/*.py` | Files of the project, relative to the project folder |
| `!docs/**` | Removes files, relative to the project folder |
| `/compose.yaml`, `/tools/testing/**`, `/**/*.py` | Files relative to the workspace root, such as a shared script, or each file of one type for a check of the whole workspace |
| `!/tools/testing/fixtures/**` | Removes files, relative to the workspace root |

These rules apply to patterns:

- A pattern without wildcards that names a file adds that file, also when git ignores it.
- A pattern that starts with `/` also selects the files of nested projects. For example, `/**/*.py` selects each Python file that git tracks in the workspace.
- A pattern cannot contain a `..` segment.

The key records each selected path relative to the workspace root.

## Other task keys

- `outputs`: the files that the task writes, as patterns in the project folder. urepo keeps them in the store. A file that git tracks cannot be an output.
- `cache = false`: the task runs each time, and urepo records nothing for it.
- `local = true`: urepo keeps the record of the task only in the local store.
- `confirm`: a question that urepo asks before the task runs. `--yes` answers it.
- `platform = "any"`: the task has one key for all operating systems and processors.
- `runner` and `platform`: the CI runner label of the task, and its platform when GitHub does not host that runner. See [Which tasks run, and where](../guides/ci.md#which-tasks-run-and-where).
- `cpus`: the number of processors that the task gets.

The [configuration reference](../reference/config.md#project-file) gives the type and the default of each key.

## The variables of a task

A task starts with an empty environment. Thus a variable that the task does not declare cannot change a stored result. urepo adds variables in this order. A later variable replaces an earlier variable with the same name.

1. `PATH`, which is not in the key. It holds these folders, in this order:
   - The folders of the locked tools of the project.
   - `$CARGO_HOME/bin`, or `$HOME/.cargo/bin`.
   - The folder that has `cargo` on your `PATH`, when the folder before has no `cargo`. An example is a rustup that a package manager installed.
   - A fixed system path.
2. `HOME`, `TMPDIR`, `LANG`, `TERM`, `CARGO_HOME`, and `RUSTUP_HOME`, copied from the caller when they are set. On Windows, urepo also copies `USERPROFILE`, `TEMP`, `TMP`, `PATHEXT`, and `SYSTEMROOT`. These variables are not in the key.
3. `UREPO_CPUS`, the number of processors of the task, and `UREPO_ROOT`, the absolute path of the workspace root. A task can call a shared script as `"$UREPO_ROOT/tools/check.sh"`. These variables are not in the key, because they are different on each machine and worktree.
4. `UREPO_PORT_<PROJECT>_<PORT>`, the ports of the [stacks](tools-and-stacks.md#stacks) of the worktree, and `UREPO_STACK_<PROJECT>`, the Compose project name of each stack. These variables are not in the key.
5. The `[env]` table of the workspace, then the `[env]` table of the project. The key holds their values.
6. The caller variables that the task names:
   - `pass`: the key holds their values.
   - `secrets`: the key holds only their names. urepo masks their values in the output. A task with `secrets` keeps its records only in the local store.
   - `ambient`: the key does not hold them.

### Ambient variables

Use `ambient` for a variable that changes how a task runs, but not what it makes. Examples are the address and the token of a build cache (`ACTIONS_CACHE_URL`, `ACTIONS_RESULTS_URL`, `ACTIONS_RUNTIME_TOKEN`), `CI`, `DOCKER_HOST`, and a hint for the number of workers.

- A task lists these variables in `[task.<name>] ambient`.
- A top-level `ambient = [...]` list in the root file adds names to each task of the workspace. Write it before the first table.
- A project file cannot have a top-level `ambient`. urepo refuses it and tells you to move the names to the tasks that need them.

No key holds an ambient variable. Thus urepo uses a record made with one value also for a different value. Put a variable that changes the outputs in `pass`.

## Keys

Before urepo runs a cached task, it makes a key document in canonical JSON. It hashes the document with BLAKE3 into a key, `b3:<hex>`. The key document holds these items:

- The task address, the supplier, the schema version of the extension, and the exact `run` commands.
- The values of `[env]` and `pass`, and the names in `secrets`.
- The pinned tool versions, and the SHA-256 checksums that the lock records for their archives.
- The platform, `<os>-<arch>` or `"any"`.
- The content hash and the executable bit of each input file, and the extra inputs that extensions add.
- For each task in `after`, the hash of its outputs, or its key when it declares no outputs.

A local task without outputs, such as the `install` task of `js`, sets only the order. Its key does not go into the keys of the tasks that wait for it. Thus a portable key never holds a key of one machine.

### Ignored files

The input files skip each file that git ignores. urepo reads three sources of ignore rules:

- The `.gitignore` files of the repository.
- The exclude file of the repository: `.git/info/exclude`. In a linked worktree or a submodule, it is the `info/exclude` of the git folder that the `.git` file names.
- Your global excludes file. This is the file that `core.excludesFile` names in `~/.gitconfig` or `$XDG_CONFIG_HOME/git/config`. Without that setting, it is `$XDG_CONFIG_HOME/git/ignore`, or `~/.config/git/ignore`.

The global excludes file is different on each machine. Put the ignore rules that a task needs in the `.gitignore` of the repository.

### Early cutoff

The key of a task holds the hash of the outputs of each task in `after`. Sometimes a task runs again after an edit, but makes outputs with the same bytes. Then the keys of the tasks that wait for it do not change, and these tasks stay `current`.

### Required paths

An extension can name paths that must exist on disk, such as `node_modules` for the `js` task `install`. When such a path is missing, the task is stale (`missing <path>`). urepo runs it again, also when the local store has its key.

### Kept file hashes

urepo keeps the hash of each input file in `.urepo/local/hashes.json`, with the size, the executable bit, and the modification time of the file. On the next command, urepo reads only the metadata of each file. When the metadata is the same, urepo uses the kept hash and does not read the file.

urepo reads a file again when the file changed less than two seconds before urepo kept its hash. A dry run uses the kept hashes, but does not write them. [Limits](../reference/limits.md#design-and-operational-limits) tells when a kept hash can be wrong.

### Why a task is stale

`urepo task why <project>:<task>` compares the current key document with the document of the last run on this machine. urepo keeps these documents in `.urepo/local/keys/`. The command shows the key fields and the files that changed.

## How tasks run

The scheduler runs the ready tasks in parallel, up to the number of processors of the machine. It obeys the `cpus` of each task. Each task ends in one of these states:

| State | Meaning |
| --- | --- |
| `ran` | The task ran and succeeded |
| `current` | The store had a record for the key, so the task did not run |
| `failed` | The task ran and failed |
| `blocked` | A task that it waits for failed, or `--fail-fast` stopped the run |
| `not applicable` | A tool of the task has no archive for this platform |

A dry run and `urepo task list` also show `stale` (the task must run) and `waiting` (the task waits for a stale task).

When urepo gets `SIGINT` or `SIGTERM`, it stops the running tasks and records nothing for them. The next run runs them again. [Commands](../reference/cli.md#signals) tells what urepo prints.

## The store

The store keeps a record for each task that succeeded, and the blobs of its outputs and its log. A failed task never gives a record.

### The local store

The local store is in `~/.urepo/store/v1/`. It holds the records, the blobs compressed with zstd, data about failed tasks, unpacked output trees, and the time of the last use of each entry.

A record is valid only when its `outputs` blob and its `log` blob are in the same store. [Messages](../reference/messages.md) shows the record format.

Use `urepo store status` to see the size of the local store. Use `urepo store clean` to delete the least recently used entries down to `[store] keep`, or `urepo store clean --all` to delete all entries.

### The remote store

A remote store is an S3-compatible bucket that the root file names:

```toml
# .urepo/urepo.toml
[workspace]
name  = "cloud"
urepo = "202612.4.1"

[store]
remote = "s3://acme-urepo"
keep   = "40GB"
```

The bucket holds records under `trusted/`. Only a GitHub Actions job for a push to `main` writes there. Pull requests and laptops only read. [The store](../guides/ci.md#the-store) in the CI guide tells how to configure the access.

urepo looks for a record first in the local store, then in `trusted/`. It copies a remote record and its blobs to the local store. It restores the outputs atomically, and it never changes a file that git tracks.

A bucket that urepo cannot read or write never makes a run fail. urepo prints a warning and continues with the local store.

`UREPO_STORE_REMOTE=off` stops the use of the remote store for one process. urepo then does not read or write the bucket, and it uses only the local store. Use it for runs that have no credentials for the bucket, such as pull requests from forks. A value other than `off` or empty is an error.
