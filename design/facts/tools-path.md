# Facts: pinned tools on the shell's PATH (shims)

Scope: the promise in DESIGN.md "Tools": one folder on `PATH`, the pinned `python` inside a repository, the next one on `PATH` outside it, no `exec`, no `activate`. Experiments ran on macOS 27.0.1 arm64, in `scratchpad/facts-tools/` (a 540 KB Rust shim that uses `toml_edit` and reads the real `2xf` root file and lock). Nothing was installed and no profile was changed.

## Answer 1: the design of the folder

How others do it:
- **pyenv/rbenv**: a shim folder first on `PATH`; one small script per program name of every installed version; the shim gives the command to pyenv, which picks the version from `PYENV_VERSION`, then `.python-version` in the current folder and its parents, then the global file. New names need `pyenv rehash` (pyenv README, "Understanding Shims").
- **asdf**: script shims that run `asdf exec`; a program installed outside a plugin (`npm install -g yarn`) needs `asdf reshim nodejs <version>` (asdf-vm.com/manage/core.html).
- **mise**: on Unix "each shim is a symlink to the `mise` binary"; on Windows a copy of `mise-shim.exe`, or `.cmd` files, hard links or symlinks (`windows_shim_mode`, src/shims.rs). mise recommends `mise activate` for the shell you type into because shims do not set `[env]` variables, do not run hooks, make `which node` print the shim, and resolve the environment on every call. Shims are for IDEs and GUI apps (mise.jdx.dev/dev-tools/shims.html). Without a configured version, the shim "runs the next executable with the same name on `PATH`".
- **Volta**: on Unix a symlink to the one `volta-shim` binary per name; dispatch on the file name of `argv[0]` (`node`, `npm`, `npx`, `pnpm`, `yarn`; any other name is a package binary). The recursion guard is the variable `_VOLTA_TOOL_RECURSION`; pass-through removes the shim folder from `PATH` (crates/volta-core/src/run/mod.rs, shim.rs).
- **rustup**: proxies named `cargo`, `rustc`, ... are symlinks to `rustup`, with a hard-link fallback; the tool is the `argv[0]` name; Unix `exec`s, Windows spawns and waits (src/cli/self_update.rs, src/command.rs). Local proof: `ls -li ~/.cargo/bin` shows `cargo -> rustup`.
- **proto**: not read for this note; see "Not known".

Measured cost of a manager's shim on this Mac (mise 2026.9.12, 100 runs each): `cargo --version` direct 17.3 ms, through the mise shim 35.8 ms, so **18 ms** per call.

Recommendation, **confirmed**: the `urepo` binary itself, linked under each program name, dispatching on the file name of `argv[0]`. Four corrections:
1. **Find the version without discovery.** Walk up from the current folder. A `urepo.toml` without `name` is a project file: keep its `tools` and walk on. The first `urepo.toml` with `name` is the root: stop. Merge as `Workspace::tools_of` does (root `[tools]`, then the project's). A root `[project.a.tools]` needs the folder of `a`; the shim must not run discovery, so it reads that from discovery's cache, and without a cache it uses root `[tools]` (see Not known).
2. **Find the program by looking, not by a map.** For each pinned tool, in the order a task's `PATH` has them, look for `<name>` in that tool's `bin` folders (catalog.toml). The first hit wins. Then `tsc` after `npm i -g typescript` and `ruff` after `pip install ruff` work with no rehash.
3. **"Steps aside"** means: outside a repository, or when no pinned tool of this repository has the name, search `PATH` with the shim folder removed, and `exec` the first hit **with the shim folder removed from the child's `PATH` too**. Without that last part, two shim managers call each other forever. Proof: with `scratchpad/facts-tools/sym` first and mise's shims second, `python` in `/tmp` ran our shim 17 times per second, looping through mise's shim, until killed. With the folder removed from the child's `PATH`, mise printed its own error at once. When nothing is found: `urepo: python is not pinned here, and no other python is on PATH` and exit 127.
4. **Guard recursion twice**: skip a candidate that is the same file as the running binary (same device and inode, which catches a second path to the shim folder), and set `UREPO_SHIM=<depth>`; stop above 4 with an error, as Volta does.

When the shim runs a pinned tool, it puts the project's tool folders first on the child's `PATH`, the same folders a task gets first. So `npm`'s `#!/usr/bin/env node` finds the real `node` without a second shim, and a script that changes folder keeps one Node.

Startup budget (same Mac, mean of 300-500 runs, `scratchpad/facts-tools/bench.sh`):
```
uv direct                      4.38 / 4.67 ms
uv via symlink shim            5.91 / 6.05 ms   (+1.5 ms: walk up, parse root file + 8 KB lock, exec)
uv via hardlink / copied shim  6.01 / 5.90 ms
/usr/bin/true direct           1.29 ms
true via shim, step aside      2.68 ms          (+1.4 ms)
urepo 202612.4.6 --version     3.05 ms          (14 MB binary, Security + CoreFoundation linked)
```
So the real binary will add about 2 to 2.5 ms, under the 5 ms target, if shim mode branches first in `main`: before the async runtime, argument parsing, and the switch to the pinned urepo. The switch to the pinned urepo must not run in shim mode: it would add a second process start for each call.

Program names: the folder holds a link for each program a tool ships. The catalog gains a `programs` list for each tool, for the names known before the first install: node `node npm npx corepack`; python `python python3 pip pip3` (the archive also has `python3.11`, `pip3.11`, `pydoc3`, `idle3`, `2to3`, `python3-config`); uv `uv uvx`; pnpm `pnpm`; bun `bun bunx` (the archive has only `bun`; bun acts as `bunx` when `argv[0]` is `bunx`); pulumi `pulumi`; railway `railway`. `[tool.<name>]` gets `programs`, with the default `[<name>]`. The set is refreshed at `urepo install`, after any tool install, and on each `urepo run` (a few `readdir` calls). A name in an installed tool's `bin` folder is added. `node_modules/.bin` and `.venv/bin` are not our job: `npm run`, `pnpm exec`, `npx`, and `uv run` put them on `PATH`, and an activated venv comes before our folder.

## Answer 2: Unix

- **Symlink.** `argv[0]` is the link's name (proof: `SHIM_DEBUG=1 sym/uv` prints `argv0=".../sym/uv"`). On macOS `current_exe()` gives the link path, not the target; on Linux it reads `/proc/self/exe`, which resolves links. So the shim must take its folder from the known install folder (`~/.urepo/bin`), not from `current_exe()`.
- **Hard link and copy go stale.** After the binary was replaced (new inode 185491288), `hard/uv` still had inode 185455234, so it ran the old shim. A symlink follows an upgrade with no work. Use symlinks on Unix.
- **macOS signing.** The release binary is ad hoc, linker-signed (`codesign -dv`: `flags=0x20002(adhoc,linker-signed)`). A copy keeps the signature. Files have `com.apple.provenance` and no `com.apple.quarantine`, so Gatekeeper does not check them. An in-place `cp` over a binary that had run did not fail here; still, replace files with write-then-rename, as `install.sh` does.
- **`exec`.** The same process continues: the exit code passes through (`python -c 'raise SystemExit(7)'` gives 7), a signal ends it as usual (SIGTERM gives 143), and the parent PID is the shell's. Nothing is left to forward.
- **Shebangs.** `#!/usr/bin/env node` finds the shim by `PATH`, and the shim resolves from the current folder. Proof: a script in `2xf` printed `~/.urepo/tools/node-24.18.0-e1a9.../bin/node`.
- **Tools that read their own path.** The shim `exec`s the absolute path in `~/.urepo/tools`, so Python sees its real prefix (`sys.executable` and `sys.prefix` point into the tool folder). A venv made through the shim records the real folder (`pyvenv.cfg`: `home = ~/.urepo/tools/python-3.14.8-54ea.../python/bin`). It breaks when that folder is cleaned up, as a uv venv does.

## Answer 3: Windows (not tested; from sources)

- Volta (main): a `.cmd` file (`@echo off` / `volta run %~n0 %*`) and an extensionless bash script for Git Bash, so no admin rights or developer mode are needed (shim.rs). Its MSI puts `Program Files\Volta` on the **system** `Path` (docs.volta.sh/advanced/installers).
- rustup: proxies are symlinks, with a hard-link fallback, and hard links are forced on Windows CI. It runs `cmd.status()` and sets `SetConsoleCtrlHandler` to a handler that returns `TRUE`, so the child takes Ctrl-C (src/command.rs). It also puts the child in a job object (`job::setup`).
- Scoop: `shim.exe` is copied to `<name>.exe`, with `<name>.shim` (`path = "..."`). A `.cmd` or `.bat` target gets a `.cmd` file and a bash script. A `.ps1` target gets `.ps1`, `.cmd` and bash scripts (lib/core.ps1).
- mise: `windows_shim_mode` = `exe` (copy of `mise-shim.exe`, which starts `mise`), `file`, `hardlink`, or `symlink`.

Recommendation: a **hard link** of `urepo.exe` as `<name>.exe`, with a copy when a hard link fails. A `.cmd` shim would bring cmd.exe argument quoting and the "Terminate batch job (Y/N)?" prompt on Ctrl-C. `.exe` names work the same in cmd, PowerShell and Git Bash (Git Bash adds `.exe`). Hard links go stale like copies, so the installer and every `urepo install` rebuild the set. A running `.exe` cannot be overwritten but can be renamed, so write `name.exe.new`, rename the old file away, then rename the new file into place. The shim spawns the child with inherited handles, sets a Ctrl-C handler that returns `TRUE`, puts the child in a kill-on-close job, waits, and exits with the child's code. `npm`, `npx` and `corepack` are `.cmd` files in Node's Windows zip. Run them with Rust's `Command`: since Rust 1.77 (CVE-2024-24576) it quotes `.cmd` arguments for `cmd.exe` and refuses arguments it cannot quote safely. Step-aside search goes folder by folder through `PATH` with each `PATHEXT` extension. Our `npm.exe` comes before any later folder's `npm.cmd` because cmd and PowerShell search folders in `PATH` order.
Today: `install.ps1` copies `urepo.exe` to `%USERPROFILE%\.urepo\bin`, puts that folder first on the **user** `Path` (`HKCU:\Environment`, raw, then a variable broadcast), updates `$env:Path` for the current session, and appends to `$env:GITHUB_PATH`. Windows builds `Path` as the **machine** entries, then the user entries. So a machine-wide `C:\Program Files\nodejs` or Python comes before our folder. The Store `python.exe` alias in `%LOCALAPPDATA%\Microsoft\WindowsApps` is a user entry and comes after ours.

## Answer 4: CI and containers

GitHub Actions: a line appended to `$GITHUB_PATH` is put first on `PATH` for each later step of the job, but not for the current step. `install.sh` and `install.ps1` already do this. So our folder comes before `/usr/bin` and the runner's tool cache. A later `actions/setup-node` or `setup-python` step also prepends, and then wins. The generated workflow must not use them. Docker: a `RUN` step does not read `~/.profile`, and the installer cannot change the `PATH` of later layers. The Dockerfile needs `ENV PATH="/root/.urepo/bin:$PATH"`. The installer prints that line when it finds `/.dockerenv` or `/run/.containerenv`.

## Answer 5: tasks

Confirmed. `task_variables::variables` builds `PATH` as `toolbox.search_path(project)` (the tool folders), then `system_path` (`$CARGO_HOME/bin`, the folder of `cargo`, then `/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin`; on Windows the Git folders, `System32` and the system root). The caller's `PATH` is not passed, so the shim folder never reaches a task, and a task pays nothing. This stays as it is, with the task key, `PATH` excluded from the key, and `overlay` (used by release capabilities). `Toolbox::command` and `Toolbox::run`, which only `urepo exec` uses, go.

## Answer 6: first use

The lock entry exists and the folder is missing: print one line to stderr, `urepo: installing node 24.18.0 (first use)`, then call `archive::install`, then run the tool. With a terminal, show progress on that line. `archive::install` already checks the hash, unpacks into a temporary folder and renames it into place, so two first uses at once both succeed, and the second rename loses harmlessly. A per-tool lock file (`~/.urepo/tools/.<tool>-<version>.lock`, `flock` or `LockFileEx`) only stops the second download. Add it, because a large Python archive downloaded twice is slow.
No lock entry for the pin: the shim does not write `urepo.lock`, because typing `python` should not change a tracked file or wait for several platforms' archives. It fails: `urepo: python 3.13.2 is not in urepo.lock` / `fix: urepo install` (exit 1). `urepo install` and `urepo run` write the lock on a laptop and fail in CI, as the design says.

## Answer 7: what carries over

Unchanged: `archive.rs` (download, checksum, atomic unpack, 306 lines), `catalog.rs` + `catalog.toml` (today the seven tools; the design adds `cargo-nextest`; `python` at catalog.toml line 21, `node` 56, `uv` 90, `bun` 124, `pnpm` 158, `pulumi` 192, `railway` 228; `[tool.<name>]` and `.urepo/tools` files replace a bundled one), `lock_store.rs`, `vendor.rs`, `tool_error.rs`, `toolbox.rs` (`search_path`, `install`, `missing`, `folder_of`: `~/.urepo/tools/<tool>-<version>-<sha256>`), `urepo_release.rs`, `tool_install_view.rs`, `tool_lock_view.rs`, `tool_list_view.rs`.
Removed: `tool_activate_view.rs` (108), `tool_shell_view.rs` (178), `command.rs` except `overlay` (~90), and the `exec`/`activate`/`tool shell` parts of `crates/cli/src/tool.rs` (~150): about 520 lines.
New: shim mode in `main` (dispatch, walk up, merge pins, project from the cache, find the program, `exec`, step aside, guards) ~250; the Windows child, Ctrl-C handler and job ~80; the link folder (create, refresh, rename on Windows, run from install, upgrade and `urepo run`) ~120; the `programs` catalog key ~30; installers ~40 (sh + ps1); tests ~300. About **520 lines of code + 300 of tests**, so the code size stays about the same.

## Answer 8: edge cases

- **`sudo`**: sudoers `secure_path` replaces `PATH`, and root has a different home, so `sudo python` gets the system Python. Keep that and document it; use `sudo ~/.urepo/bin/python` (the shim works from any path because it dispatches on the name and the folder).
- **cron, launchd, systemd units**: no profile, so the folder is not on `PATH` and the current folder is often `$HOME`. Use `cd /repo && urepo run x`, or `cd /repo && ~/.urepo/bin/python ...`.
- **IDEs**: VS Code and JetBrains read the login shell's environment once, which gives them the shim. The shim resolves in each child process's folder, so following pins is better than with a hook (the reason mise keeps shims). An IDE that stores a resolved interpreter path keeps it; point it at `.venv`.
- **`which python`** prints `~/.urepo/bin/python`, as with mise and Volta. The real path: `python -c 'import sys; print(sys.executable)'`, or `urepo install --json`.
- **A repository inside a repository**: the nearest root file (with `name`) wins, as `find_workspace` does today.
- **direnv**: its `PATH_add`, `layout python` and `use mise` come before our folder and win. That is correct; urepo does not fight them.
- **Homebrew or mise earlier on `PATH`**: the first folder wins. This Mac has `~/.local/share/mise/shims` first and `/opt/homebrew/bin` second. Homebrew's `brew shellenv` usually runs in `.zprofile`, before `.zshrc`, so the installer's line still wins; `mise activate`, `pyenv init` or `brew shellenv` later in `.zshrc` would win. `urepo install` and `urepo run` warn when a pinned name on the caller's `PATH` does not resolve to our folder: `python on your PATH is /opt/homebrew/bin/python3, not urepo's` / `fix: put ~/.urepo/bin first in ~/.zshrc`.
- **No build for this platform**: inside the repository, the shim does not step aside, because a pin is a pin. `urepo: python 3.11.14 has no build for linux-riscv64` (exit 1).

## The recommended design

Folder: `~/.urepo/bin` on Linux and macOS, `%USERPROFILE%\.urepo\bin` on Windows (where `urepo` already lives; `UREPO_HOME` moves it). It holds `urepo` and one link per program name: the `programs` of each catalog tool, of each `[tool.<name>]` seen, and every name in an installed tool's `bin` folders. Unix: symlinks to `urepo`. Windows: hard links (copy as fallback) of `urepo.exe` as `<name>.exe`. The installer, `urepo install`, and `urepo run` rebuild the set.

Dispatch (in `main`, before anything else):
1. `name` = the file name of `argv[0]`, without `.exe` and lowercased on Windows. If it is `urepo`, run the CLI.
2. If `UREPO_SHIM` > 4, fail: `urepo: python calls itself through ~/.urepo/bin` (exit 1). Set `UREPO_SHIM` to depth + 1.
3. Walk up from the current folder. Collect `tools` of each project `urepo.toml` and stop at the first one with `name`. None: go to step 8.
4. Merge pins: root `[tools]`, then `[project.<p>.tools]` for the project of this folder (from the discovery cache), then the project file's `tools`.
5. For each pinned tool, in task `PATH` order, find `name` in its `bin` folders under `~/.urepo/tools/<tool>-<version>-<hash>` (hash from `urepo.lock`, this platform). Not installed and `name` is in its `programs`: install as in Answer 6. No tool has `name`: go to step 8.
6. Build `PATH` as the project's tool folders, then the caller's `PATH` without the shim folder.
7. Unix: `exec` the absolute path with `argv[0]` = `name`. Windows: spawn the child (inherited handles, kill-on-close job, Ctrl-C ignored in the parent), wait, and exit with its code.
8. Step aside: search the caller's `PATH` without the shim folder, and skip a candidate that is the same file as `urepo` (on Windows, try each `PATHEXT` extension in each folder). Run the first hit as in step 7, with the shim folder removed from its `PATH`. No hit: `urepo: python is not pinned here, and no other python is on PATH` (exit 127).

## Not known

- Nothing on Windows was run: the hard link set, Ctrl-C through a spawned child in Windows Terminal, cmd and PowerShell, `npm.cmd` started from a Rust child, the `PATHEXT` search, Defender's cost per process start (likely 5-20 ms, more than on Unix), and whether machine-wide `C:\Program Files\nodejs` beats the user `Path` in practice (Windows docs say machine entries come first). Linux timing was not measured.
- proto's shim design was not read.
- How the shim maps a folder to a project for a root `[project.a.tools]` without discovery depends on how project names come from folders, which this note did not settle. The discovery cache's format and place are not designed yet.
- The real `urepo` binary's shim-mode startup was estimated from `urepo --version` (3.05 ms) and the experiment, not measured.
- The macOS failure from overwriting a signed binary in place (reported on Apple's forums) did not reproduce here.
