# Tools and stacks

urepo pins the exact version of each tool, and every machine checks each download against a locked checksum. Thus each laptop and each CI runner runs the same binaries. urepo also gives each git worktree its own Docker Compose project and ports, so two worktrees can run the same stack at the same time.

## Tools

### Pin a tool

Declare exact tool versions in the root file. A project file can set a different version for one project:

```toml
# .urepo/urepo.toml
[workspace]
name  = "cloud"
urepo = "202612.4.1"

[tools]
node   = "24.18.0"
python = "3.11.14"
uv     = "0.10.9"
```

```toml
# apps/api/urepo.toml
[project]
name = "api"

[tools]
python = "3.13.2"
```

urepo refuses version ranges and wildcards.

The built-in catalog has `python`, `node`, `uv`, `pnpm`, `bun`, and the deploy tools `pulumi` and `railway`. It covers Linux, macOS, and Windows, on `x86_64` and `aarch64`.

rustup and `rust-toolchain.toml` manage Rust. The `cargo` extension adds `rust-toolchain.toml` to the inputs of its tasks. urepo refuses `rust` in `[tools]`.

### Add a tool that the catalog does not have

Write a tool file, `.urepo/tools/<tool>.toml`. The file gives the address of the archive and, for each platform, the archive format and the folders that go on `PATH`. [Tool file](../reference/config.md#tool-file) gives its keys.

After that, `[tools]` pins the tool, `urepo tool lock` locks it, and tasks find it on `PATH`, as with a catalog tool. A tool file with the name of a catalog tool replaces the catalog tool.

### Lock the tools

Run `urepo tool lock` after you change a pin, and commit `.urepo/urepo.lock`. The lock holds the archive of each platform that the catalog entry or the tool file defines, with its SHA-256 checksum.

- The checksum comes from the file that the vendor publishes, such as the `SHASUMS256.txt` of Node or the `SHA256SUMS` of python-build-standalone.
- When the vendor publishes no checksums, as for pnpm and the Railway CLI, `urepo tool lock` downloads the archive and hashes it.
- For Python, the command finds the newest python-build-standalone release that has the version, and records its tag.

`urepo tool lock` is the only command that writes the lock. [Commands](../reference/cli.md#urepo-tool-lock) tells how it keeps and removes entries.

### Install the tools

Each machine downloads a tool, checks it against the lock, and unpacks it under `~/.urepo/tools/`.

- `urepo install` installs every locked tool of the workspace for this machine.
- A task installs the locked tools that it needs before it runs. `urepo exec` and `urepo tool shell` do the same.

### Use the tools in your shell

Your shell and the programs that you start can use the pinned versions:

- Add `eval "$(urepo activate zsh)"` to your shell profile. Use `bash` for bash, or `urepo activate fish | source` for fish. When you change folders, the hook puts the tools of the current project first on `PATH`. Then `node`, `python`, or `pnpm` that you type is the pinned version.
- Use `urepo x <command>` (the short form of `urepo exec`) to run one program with the pinned tools, such as `urepo x pnpm add zod` or `urepo x cargo test -p core`.
- Use `urepo tool shell` in an editor or a shell without a hook. It prints the `export PATH=...` line, or the fish or PowerShell form.
- Use `urepo tool list` to see the root pins and the version that each project gets.

### The pinned urepo

`urepo` in `[workspace]` pins the version of urepo itself. You install `urepo` one time, with `install.sh` or `install.ps1`. In a workspace that pins a different version, `urepo` does these steps:

1. It downloads the archive of that release for your platform into `~/.urepo/versions/<version>/`.
2. It checks the archive against the `SHA256SUMS` of the release.
3. It runs that version with the same arguments.

The download occurs one time for each version on each machine. Thus each person and each CI runner runs the same urepo. If the version folder exists but does not hold the program, `urepo` replaces the folder with a new download.

## Stacks

A project declares its local services in `[stack]`. `[project] requires` lists the projects whose stacks must also run:

```toml
# apps/api/urepo.toml
[project]
name     = "api"
requires = ["db"]

[stack]
compose = "compose.yaml"
ports   = ["api"]
```

`urepo up api` starts the stacks of `api` and `db` with one `docker compose up --wait`. Then it follows their logs. `urepo up` is the short form of `urepo stack up`.

- A service that runs one time and exits with status 0, such as a database migration, does not stop the stack.
- With `build = true` in `[stack]`, `up` builds the images of the stack first (`up --build`).

### One Compose project for each worktree

All stacks of a worktree are in one Compose project, `urepo-<workspace>-<worktree id>`. A command gives Compose the files of each stack that it covers, in order and one time each, as `--file`. It gives their `profiles` as `--profile`. This has these results:

- The services of different stacks share the default network of Compose.
- The `depends_on` of a service can name a service in the stack of a different project.
- A service in two profiles runs one time.

Compose reads only the listed files. To use an override file, list it in `compose`. When the files are in different folders, Compose resolves relative paths in all files from the folder of the first file.

A root `compose.yaml` can hold all services in profiles. Each project then names its profile:

```toml
# apps/web/urepo.toml
[project]
name     = "web"
requires = ["api"]

[stack]
compose  = "../../compose.yaml"
profiles = ["web"]
```

### Ports

Each git worktree gets a block of 64 host ports between 20000 and 32735. A hash of the worktree folder selects the block, so urepo records nothing.

- The port names in `ports` get the ports of the block in order. The projects come in the order of their names.
- Before `urepo up` starts a stack, it makes sure that no other program uses its ports. It names the port that is in use.
- Compose and the tasks of the workspace get each port as `UREPO_PORT_<PROJECT>_<PORT>`. The name is in upper case, and `_` replaces `/`, `-`, and `.`.
- Tasks also get `UREPO_STACK_<PROJECT>`, the Compose project name of the worktree. A task can then read the logs of a service, such as `docker compose --project-name "$UREPO_STACK_API" logs db`, or run a container on the network of the stack.

Each worktree also gets its own network and volumes. Thus two worktrees can run full stacks at the same time.

### Stop and inspect stacks

Use `urepo stack down` to stop stacks, `urepo stack status` to list the running services, and `urepo stack logs` to follow the logs. [Commands](../reference/cli.md#stack) gives their arguments.
