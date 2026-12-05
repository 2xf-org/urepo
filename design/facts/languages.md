# Facts: the three language extensions

Facts for `urepo-lang-rust-cargo`, `urepo-lang-python-uv` and `urepo-lang-js-npm`, checked on 2026-12-05 against 2xf (HEAD of `main`), against real workspaces of each kind, and against made-up workspaces. Tools: cargo 1.94.0, uv 0.13.1, npm 11.16.0, bun 1.3.10. No pnpm or Yarn was on the machine, and no `pnpm-lock.yaml` or `yarn.lock` was available. The lockfile readers used for the proofs were small scripts, about 40 lines each.

Today's code: `crates/ext/src/cargo.rs` gives tasks only to the workspace root (`cargo test --workspace --locked`); members have no task. Each lockfile is a plain input file of every task under it (`SHARED_FILES` in `cargo.rs`, `uv.rs`, `js.rs`), so any lockfile change runs every project of that lockfile. No code reads a lockfile's contents. That is correct but not fine-grained.

## Answer 1: lockfile to projects

The method for all six formats is the same: read the lockfile directly, start at the member's own entry, follow every dependency edge of every kind (normal, dev, build, optional, peer, all extras, all groups, all platforms and markers), and hash the sorted list of `(name, version, source, checksum)` of the non-local packages reached. Ignoring features and markers makes the set a superset of what any build uses, so a change is never missed; the cost is an extra run now and then.

| Lockfile | Detect | Member entry | Edges | Checksum field |
| --- | --- | --- | --- | --- |
| `Cargo.lock` | top `version = 3` or `4` (v4 since Cargo 1.78 changes only git URL encoding) | `[[package]]` without `source` | `dependencies = ["name", "name ver", "name ver (source)"]`; the extra words appear only when the name is ambiguous | `checksum`; git: the `#commit` in `source` |
| `uv.lock` | `version = 1`, any `revision` | `source = { editable / virtual / directory = ... }` | `dependencies`, `[package.optional-dependencies]`, `[package.dev-dependencies]`; entries can carry `version`/`source`/`marker` | `sdist.hash` and `wheels[].hash` |
| `package-lock.json` | `lockfileVersion` 2 or 3 (read `packages`; v1 has only `dependencies`: cannot tell) | key = member folder; `node_modules/<name>` with `link: true` points at it | `dependencies`, `devDependencies`, `optionalDependencies`, `peerDependencies`, resolved by Node's walk up `node_modules` | `integrity`, `resolved` |
| `pnpm-lock.yaml` | `lockfileVersion: '9.0'` | `importers.<folder>` | importer deps (`version: link:..` is a member) → `snapshots.<name@ver(peers)>.dependencies/optionalDependencies` | `packages.<name@ver>.resolution.integrity` |
| `yarn.lock` Berry | `__metadata.version` (6 to 8) | key `name@workspace:<folder>` | `dependencies`, `peerDependencies` → the entry whose comma-separated key holds `name@npm:<range>` | `checksum`, `resolution` |
| `yarn.lock` classic | first line `# yarn lockfile v1` | none: members are not in the file | the member's `package.json` ranges → entry key `name@range` → its `dependencies`, `optionalDependencies` | `integrity`, `resolved` |
| `bun.lock` | JSONC, `lockfileVersion: 1` | `workspaces.<folder>` | workspace deps → `packages.<key>` tuple `[ "name@ver", registry, {deps}, integrity ]`; nested keys `parent/name` follow the hoisting walk | the 4th tuple item |

Root entries: uv and npm put the workspace root's own dependencies (for example a root `dev` group that holds `pytest`, or root `devDependencies` that hold `vitest`) where every member's tests reach them. So each member's set also takes the closure of the root entry. Without it, a bump of the root's test tool would not run any member.

Shelling out is never needed, and is worse: `cargo metadata --locked --offline` (without `--no-deps`) fails with an empty `CARGO_HOME` (`error: no matching package named serde found ... you're using offline mode`), because it reads every dependency's manifest. `uv export` and `npm ls --package-lock-only` work offline but cost a process per member.

**Proofs.** On a real workspace of each kind:

- Cargo: the lock closure of each member equals `cargo metadata --all-features` `resolve.nodes`. Without `--all-features`, metadata gives fewer packages, which shows that the lock is the safe superset. A bump of a package that one member uses changed only that member's fingerprint.
- uv: the member's own closure equals `uv export --package X --no-default-groups`, and own plus root equals `uv export --package X --all-groups`. A bump of a package that one member uses changed only that member's fingerprint. A bump of `pytest` (a root group) changed every member, which is correct.
- npm: every package that `npm ls --package-lock-only --all -w` lists is in the set. The set also holds the wasm fallback of an optional dependency (`@emnapi/*`, `@napi-rs/wasm-runtime`), a superset as intended. A bump of a package that one member uses changed only that member.

pnpm, Yarn and bun: method from the format above; not run (no tool, no sample lockfile). bun 1.3.10 writes `workspaces` and `packages: {"a": ["a@workspace:p/a"]}` for a local workspace (seen); registry tuples not seen.

**The extension says "I cannot tell"** (then the change touches every project of that lockfile) when: the lockfile is missing or of an unknown version; a member has no entry (stale lock; the `--locked` task fails anyway); an edge resolves to zero entries; Yarn classic (members are not in the file, so links cannot be checked); an npm `file:` package outside the lockfile's folder whose dependencies the lock does not hold. That last case is real: `2xf/packages/sites/package-lock.json` lists `../design` with 80 dependencies that resolve to nothing in that lock.

## Answer 2: members and links

**Cargo.** Use `cargo metadata --no-deps --offline --format-version 1` and keep today's cache keyed on the manifest hashes. It is fast (a few hundredths of a second) and works with an empty `CARGO_HOME`. It applies rules that a TOML parser would have to copy: `members`/`exclude` globs, "all path dependencies residing in the workspace directory automatically become members", `package.workspace`, inherited `dep.workspace = true`, renamed and target-specific dependencies ([workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html)). A link is a `dependencies[]` entry with `path`; `kind` is `null`, `dev` or `build`. A path dependency on an excluded crate is a link to a crate that is its own root.

Several workspaces: each `Cargo.toml` with `[workspace]` is a root; a crate belongs to the nearest one above it that lists it, or to the one that `package.workspace` names, else it is its own root ([workspaces](https://doc.rust-lang.org/cargo/reference/workspaces.html)). 2xf has four independent workspaces (`apps/2xf.cloud`, `apps/2xf.fund`, `packages/axis`, `packages/subway`), each with its own `Cargo.lock` and `rust-toolchain.toml`. `apps/2xf.cloud` lists members outside its folder (`../../packages/cloud/bindings`), so one workspace is not one folder. Four more workspaces sit in `apps/2xf.dev/.docs/`, which `.gitignore` hides; discovery must skip ignored folders.

**uv.** Parse `pyproject.toml`: `[tool.uv.workspace] members/exclude` globs (relative to the root; each match must hold a `pyproject.toml`; the root is also a member) ([uv workspaces](https://docs.astral.sh/uv/concepts/projects/workspaces/)). A link is a name in `dependencies`, `optional-dependencies` or `[dependency-groups]`, PEP 503 normalised, that matches a member and has a source `{ workspace = true }` (root sources apply to all members) or a `{ path = ".." }` that points at a project. Without such a source uv takes the name from the index, so a name match alone is not a link. `uv.lock` holds the same facts (`[manifest] members`, local `source`, edges), so the extension can check the two against each other. `uv workspace list` prints names; `uv workspace metadata` prints JSON but says "experimental and may change" in 0.13.1, so do not depend on it. A folder that the root excludes can hold its own `uv.lock`, and is then its own workspace.

**JS.** Members: `workspaces` in `package.json` (npm, Yarn, bun; an array or `{packages: [...]}`), `packages` in `pnpm-workspace.yaml` (pnpm). A link is a dependency whose name is a member name, with `workspace:` (pnpm, Yarn Berry, bun) or any range for npm. The lockfile confirms it: npm `node_modules/<name>` has `link: true` and `resolved: "<folder>"`; pnpm `link:`; bun `name@workspace:<folder>`.

## Answer 3: root files for `{context}`

Proven on scratch workspaces (`a`, `b` needs `a`, `c` independent, each with one registry package):

| Case | Result |
| --- | --- |
| Cargo, `c/` left out, `members = ["crates/*"]` | `cargo build --locked -p b`: `cannot update the lock file ... because --locked was passed` |
| Cargo, `c/` left out, explicit members | `failed to read .../crates/c/Cargo.toml` |
| Cargo, member list rewritten to `a, b` | `cannot update the lock file` (rewriting breaks `--locked`) |
| Cargo, `c/Cargo.toml` only, no `src` | `no targets specified in the manifest` |
| Cargo, `c/Cargo.toml` + empty `c/src/lib.rs` | `cargo test --locked -p b` passes; `Cargo.lock` byte-identical |
| Cargo, same, but `c` declares `[[bin]] path = "src/bin/x.rs"` that is absent | passes |
| uv, `c/` left out (glob or explicit) | `uv sync --frozen --package b` passes; `uv sync --locked` fails: `needs to be updated` |
| npm, `c/` left out (glob or explicit) | `npm ci --offline` and `npm ci -w b` pass |

`cargo chef prepare` keeps every manifest, `Cargo.lock`, `.cargo/config.toml` and `rust-toolchain.toml` (its `recipe.json` skeleton lists all four members) and fills sources with dummies; it does not rewrite members. `turbo prune --docker` instead writes a pruned lockfile plus `json/` (only the needed `package.json` files) and `full/` ([turbo prune](https://turborepo.dev/docs/reference/prune)). `pnpm fetch` needs only `pnpm-lock.yaml`, `pnpm-workspace.yaml` and `patches/` ([pnpm fetch](https://pnpm.io/cli/fetch)); `pnpm deploy --filter x` makes a dedicated lockfile for one package ([pnpm deploy](https://pnpm.io/cli/deploy)).

Recipe (urepo never rewrites a lockfile; it copies files):

- **Every ecosystem:** the full folders of the project and of every project it needs, plus the manifest of every other member of the same workspace, at the same paths relative to the repository root (needed for 2xf.cloud's `../../packages/cloud/*`).
- **Cargo:** root `Cargo.toml`, `Cargo.lock`, `rust-toolchain.toml` or `rust-toolchain`, every `.cargo/config.toml` from the workspace root up to the repository root (Cargo reads config in the current folder and each parent). For each local package in `Cargo.lock` (no `source`) that is not copied in full: its `Cargo.toml` and an empty `src/lib.rs`. Build with `--locked`.
- **uv:** root `pyproject.toml`, `uv.lock`, `.python-version`, `uv.toml`. Other members are not needed. Build with `uv sync --frozen --package x` (`--locked` fails in a pruned folder, proven); the check job keeps `--locked` on the full checkout.
- **npm:** root `package.json`, `package-lock.json`, `.npmrc`; `npm ci -w x`. **pnpm:** add `pnpm-workspace.yaml`, `pnpm-lock.yaml`, `patches/`; `pnpm install --frozen-lockfile --filter x...`. **Yarn:** `.yarnrc.yml`, `.yarn/releases`, `.yarn/patches`, `yarn.lock`; `yarn workspaces focus x`. **bun:** `bun.lock`, `bunfig.toml`; `bun install --frozen-lockfile --filter x`. The pnpm, Yarn and bun lines are not proven.

Risk: the Cargo stub rule is the only one that writes a file that is not in the repository. A stub with a `build.rs`, a `links` key or a `[patch]` was not tested. If a stub breaks, the fallback is to copy every member in full (correct, but a change to any crate then changes the image input).

## Answer 4: shards

| Runner | Native | Default command for `UREPO_SHARD=i/n` |
| --- | --- | --- |
| `cargo test` | none; libtest has only name filters | `cargo nextest run --locked -p <crate> --partition slice:i/n` plus `cargo test --locked -p <crate> --doc` in shard 1 (nextest runs no doctests) |
| pytest | none; `pytest-xdist` is processes on one machine | `uv run --frozen --package <name> pytest --splits n --group i` when `pytest-split` is in `uv.lock` |
| vitest | `--shard=i/n`, "divide all tests into count equal parts"; not with `--watch` ([vitest CLI](https://vitest.dev/guide/cli)) | `vitest run --shard=i/n --passWithNoTests` |
| jest | `--shard=i/n`, 1-based ([jest CLI](https://jestjs.io/docs/cli)) | `jest --shard=i/n --passWithNoTests` |
| Playwright | `--shard=x/y`; per file unless `fullyParallel` ([sharding](https://playwright.dev/docs/test-sharding)) | `playwright test --shard=i/n` |

nextest: `slice:m/n` deals tests into buckets in turn, evenly; `hash:m/n` is stable when tests are added but uneven for small runs; `count:` is deprecated ([partitioning](https://nexte.st/docs/ci-features/partitioning/)). Every shard of one commit lists the same tests, so `slice` is disjoint and complete. Today's catalog (`crates/core/src/tool/catalog.toml`: python, node, uv, bun, pnpm, pulumi, railway) does not hold nextest; the design adds `cargo-nextest`. pytest-split splits by a committed `.test_durations` file and assumes the average time for tests without one ([pytest-split](https://jerry-git.github.io/pytest-split/)). No `pytest-split` or `pytest-shard` is in any lock of 2xf. A project can also deal sorted test files round-robin by `UREPO_SHARD` in its own test command.

For JS the extension appends the flag to the `test` script (`npm run test -- --shard=i/n`) only when the script calls `vitest`, `jest` or `playwright`.

No sharding available (no nextest pin, no `pytest-split`, an unknown JS runner): fail at plan time with "`a:test` has `shards = 2`, but `pytest-split` is not in `uv.lock`". Running everything in shard 1 would hide the mistake and gain nothing.

## Answer 5: folders to keep between CI runs

| Ecosystem | Keep | Key | Do not keep |
| --- | --- | --- | --- |
| Cargo | `$CARGO_HOME/registry/index/`, `registry/cache/`, `git/db/` ([cargo home](https://doc.rust-lang.org/cargo/guide/cargo-home.html)); `target/` | OS, arch, toolchain from `rust-toolchain.toml`, `Cargo.lock` hash; restore from the prefix without the lock hash | `registry/src/` (a second copy of every crate), `target/*/incremental` (set `CARGO_INCREMENTAL=0`); trim `target/` with `cargo sweep` or drop it above a size |
| uv | the uv cache (`UV_CACHE_DIR`), after `uv cache prune --ci` | OS, arch, Python version, `uv.lock` hash; prefix fallback ([uv on GitHub](https://docs.astral.sh/uv/guides/integration/github/)) | `.venv`: it links to an absolute interpreter path and the docs cache only the cache; `uv sync --frozen` from a warm cache is fast. Several uv versions can share one cache ([uv cache](https://docs.astral.sh/uv/concepts/cache/)) |
| npm | `~/.npm` (`npm config get cache`) | OS, arch, Node version, lockfile hash | `node_modules`: `npm ci` deletes it before it installs ([npm ci](https://docs.npmjs.com/cli/v11/commands/npm-ci)) |
| pnpm | `pnpm store path` and `pnpm cache path` | OS, `pnpm-lock.yaml` hash ([pnpm CI](https://pnpm.io/continuous-integration)) | `node_modules` |
| bun / Yarn | `~/.bun/install/cache` / `.yarn/cache` or the global cache | OS, lockfile hash | `node_modules` |

A key with the lockfile hash and a prefix fallback is correct in every row because the tools check what they take from the folder: Cargo by fingerprint, uv and npm by hash.

## Answer 6: one process per workspace

Today one cargo process runs per workspace (`cargo test --workspace --locked` on the root project), never one per crate. No timing per crate is saved in the urepo or 2xf docs.

Measured on 2xf `packages/subway` (4 crates, 342 locked packages, 10 cores, cold `target/`), `cargo test --no-run`:

```
one process per crate, one after another, shared target:  257 + 34 + 45 + 14 = 350 units compiled, 264 s
one process, -p subway-core -p subway-driver -p subway-cli -p subway-policies:  278 units compiled, 188 s
```

One process per crate compiles 72 units more (26 %) and takes 40 % longer. The extra units are shared dependencies built again with other features.

Two cargo processes on one `target/` do not run together: the second prints `Blocking waiting for file lock on artifact directory` (seen). Running crates of one workspace in parallel in one job therefore gains nothing. Cargo unifies features across the packages selected on one command line ([features](https://doc.rust-lang.org/cargo/reference/features.html)), so a different `-p` set can rebuild a shared dependency.

Recommendation, with `<c>` the crate name:

```
build   cargo build  --locked -p <c> --all-targets
test    cargo test   --locked -p <c>
lint    cargo clippy --locked -p <c> --all-targets -- -D warnings
format  cargo fmt -p <c> --check
```

When one job runs the same task for several crates of one workspace, the extension merges them into one process: `cargo test --locked --no-fail-fast -p a -p b -p c`. Cargo names each failure at the end (seen: `error: 2 targets failed:` / `` `-p a --lib` `` / `` `-p c --lib` ``), so urepo can mark `a` and `c` failed and `b` passed. Different tasks of one workspace run one after another in the job. The same merge fits uv (`uv sync --locked --all-packages --all-groups` once, then `uv run --frozen --package x pytest` per member; `uv run` does not remove what another member installed, seen) and npm (`npm ci` once at the root).

## What each extension answers

`find` answer per workspace. `workspace` groups projects into one process; `files` go into `{context}`; `stub` is what `{context}` holds of a member that it does not hold whole; `keep` is the folders to keep between runs, with `key` the files that the cache key hashes; `locked` is `null` when the extension cannot tell. The design shows a smaller form of this answer (`path`, `files`, `stub`, `keep`); the slice settles the exact fields.

```json
{"workspaces": [{"id": "cargo:.", "lock": "Cargo.lock",
   "files": ["Cargo.toml", "Cargo.lock", "rust-toolchain.toml", ".cargo/config.toml"],
   "stub": {"files": ["Cargo.toml"], "empty": ["src/lib.rs"]},
   "keep": [{"path": "~/.cargo/registry/index"}, {"path": "~/.cargo/registry/cache"}, {"path": "~/.cargo/git/db"}, {"path": "target"}],
   "key": ["Cargo.lock", "rust-toolchain.toml"]}],
 "projects": [{"name": "app", "path": "crates/app", "workspace": "cargo:.",
   "needs": [{"name": "core", "kind": "normal", "from": "crates/app/Cargo.toml"}],
   "locked": "sha256:..."}],
 "read": ["Cargo.toml", "Cargo.lock", "crates/app/Cargo.toml"]}
```

```json
{"workspaces": [{"id": "uv:.", "lock": "uv.lock", "files": ["pyproject.toml", "uv.lock", ".python-version"],
   "stub": {"files": []}, "keep": [{"path": "$UV_CACHE_DIR", "before_save": "uv cache prune --ci"}], "key": ["uv.lock", ".python-version"]}],
 "projects": [{"name": "api", "path": "services/api", "workspace": "uv:.",
   "needs": [{"name": "models", "kind": "normal", "from": "services/api/pyproject.toml"}],
   "locked": "sha256:..."}],
 "read": ["pyproject.toml", "uv.lock", "services/api/pyproject.toml"]}
```

```json
{"workspaces": [{"id": "npm:.", "manager": "npm", "lock": "package-lock.json", "files": ["package.json", "package-lock.json", ".npmrc"],
   "stub": {"files": ["package.json"]}, "keep": [{"path": "~/.npm"}], "key": ["package-lock.json"]}],
 "projects": [{"name": "@acme/web", "path": "apps/web", "workspace": "npm:.",
   "needs": [{"name": "@acme/ui", "kind": "normal", "from": "apps/web/package.json"}],
   "locked": "sha256:..."}],
 "read": ["package.json", "package-lock.json", "apps/web/package.json"]}
```

For pnpm the workspace adds `pnpm-workspace.yaml`, `patches/` and keeps `pnpm store path`; for bun, `bun.lock`, `bunfig.toml` and `~/.bun/install/cache`.

## Not applied

- The sentence that says which packages a project uses (its own lockfile entry with every kind of edge, plus the workspace root). The design keeps the short rule; the method is Answer 1.
- The sentence that a build in `{context}` uses the lockfile as it is (`cargo --locked`, `uv sync --frozen`, `npm ci`). The commands are in Answer 3.
- `urepo check` failing on a test task with `shards` that cannot split. The design fails the task with an error that names the fix.

## Not known

- pnpm, Yarn (both) and bun: lockfile closures and the `{context}` commands were not run; no tool or sample lockfile was available without a download. In particular, whether `pnpm install --frozen-lockfile` accepts a workspace whose other members are only `package.json` stubs.
- Cargo stubs with `build.rs`, `links`, `[patch]` or `[lib] path` were not tested.
- Whether `vitest --shard` with zero files in a shard fails without `--passWithNoTests`.
- Whether Cargo's `resolver.feature-unification = "workspace"` (to keep features the same for every `-p` set) is stable in the pinned 1.94.
- `uv sync --package x` does not install the root's groups; `--group dev` does (seen). The default Python `test` task must name the groups that hold `pytest`, or use `--all-groups`; which one is right was not decided.
