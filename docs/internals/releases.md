# Releases of urepo

This page tells how to release urepo itself. [Releases](../concepts/releases.md) tells how urepo releases your projects.

The four published crates release together at `workspace.package.version`: `urepo-sys`, `urepo-core`, `urepo-ext`, and `urepo-cli`. Each one pins the others with exact `=YYYYMM.DD.N` requirements. `urepo-policies` has `publish = false` and is never published.

## Versions

A version is the date of its release, in the form `YYYYMM.DD.N`:

- `YYYYMM` is the year and the month.
- `DD` is the day.
- `N` is the zero-based count of the releases of that day.

For example, the first release on 2 December 2026 is `202612.2.0`, and a second release on that day is `202612.2.1`. A Cargo version cannot have a leading zero, so 5 January 2027 is `202701.5.0`.

Cargo reads the first number as a major version. Thus it sees releases in one month as compatible, and releases in different months as breaking. Neither is a promise of compatibility. A workspace pins one exact `urepo` version in `.urepo/urepo.toml`, and `urepo` refuses version ranges.

Until the first release, `main` is one squashed commit. After the first release, `main` takes changes only through pull requests merged as one squashed commit. The title of each pull request goes into the generated notes of the next release.

## Before the tag

1. In `Cargo.toml`, set `version` under `[workspace.package]`. Also set the three `version = "=YYYYMM.DD.N"` requirements under `[workspace.dependencies]`.
2. Set `urepo = "YYYYMM.DD.N"` in `examples/tally/.urepo/urepo.toml` and `examples/release/.urepo/urepo.toml`. If necessary, update `Cargo.lock` and the golden snapshots (`UREPO_BLESS=1`).
3. Run [the verification commands](testing.md#verification-commands) and commit. Each workflow builds with `--locked`.
4. Wait until CI passes on that commit on `main`.

## The tag

Tag the commit `vYYYYMM.DD.N` and push the tag. `.github/workflows/release.yml` then runs three jobs in order:

| Job | What it does |
| --- | --- |
| Check the version | Fails if the tag, `workspace.package.version`, and the three internal `=YYYYMM.DD.N` dependencies in `Cargo.toml` do not agree |
| One for each platform | Builds `urepo` with `cargo build --locked --release -p urepo-cli` for `x86_64-unknown-linux-gnu`, `aarch64-unknown-linux-gnu`, `aarch64-apple-darwin`, `x86_64-apple-darwin`, and `x86_64-pc-windows-msvc`. It packs each build as `urepo-vYYYYMM.DD.N-<target>` with `LICENSE` and `README.md`, as `.zip` on Windows and `.tar.gz` on the other platforms |
| Publish | Writes `SHA256SUMS` for the archives. Publishes `urepo-sys`, `urepo-core`, `urepo-ext`, and `urepo-cli` to crates.io with `cargo publish --locked`, one crate at a time. Skips each crate whose version crates.io already has. Creates the GitHub release with the name of the tag, the archives, the install notes, and the changelog that GitHub generates |

crates.io keeps each published version permanently. Thus the publish job runs only after each target builds.

- The crates.io token is in the `CARGO_REGISTRY_TOKEN` secret of the `release` GitHub environment, which only `v*` tags can use. Only the `publish` job names this environment.
- crates.io never accepts the same version two times, so the job skips each crate that crates.io already has. A job can fail in the middle, for example on a server error of crates.io. When it runs again, it publishes the remaining crates and creates the GitHub release.

## What users install

- `cargo install --locked urepo-cli` builds `urepo` from crates.io.
- `cargo binstall urepo-cli` downloads the prebuilt archive for the host platform. It uses `[package.metadata.binstall]` in `crates/cli/Cargo.toml`.
- Each GitHub release has the prebuilt archives, `SHA256SUMS`, `install.sh`, and `install.ps1`.
  - The installers read the `SHA256SUMS` of the latest release, or of the release that `UREPO_VERSION` names.
  - They install the archive for the platform in `~/.urepo/bin`, and add that folder to `PATH`.
  - In GitHub Actions, they add the folder through `GITHUB_PATH`, and do not change a shell profile.
- In a repository that pins a different version, an installed `urepo` downloads `urepo-vYYYYMM.DD.N-<target>.tar.gz` (`.zip` on Windows) from that release. [The pinned urepo](../concepts/tools-and-stacks.md#the-pinned-urepo) gives the steps.

The archive names and the folder layouts in the archives must agree with `install.sh`, `install.ps1`, and `crates/core/src/tool/urepo_release.rs`.
