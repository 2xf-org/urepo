//! The package manager of a workspace: npm, pnpm, Yarn, or Bun, and what
//! each one needs.

use std::path::Path;

use urepo_api::path as folder;
use urepo_sys::Sys;

use crate::package::{MANIFEST, Package};
use crate::tree;

/// The package manager of a workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Manager {
    /// npm, with `package-lock.json`.
    Npm,
    /// pnpm, with `pnpm-lock.yaml` and `pnpm-workspace.yaml`.
    Pnpm,
    /// Yarn 1, whose `yarn.lock` starts with `# yarn lockfile v1`.
    YarnClassic,
    /// Yarn 2 and later, whose `yarn.lock` has `__metadata`.
    YarnBerry,
    /// Bun, with `bun.lock`.
    Bun,
}

/// Every lockfile that a JavaScript package manager writes.
pub(crate) const LOCKFILES: [&str; 6] = [
    "npm-shrinkwrap.json",
    "package-lock.json",
    "pnpm-lock.yaml",
    "yarn.lock",
    "bun.lock",
    "bun.lockb",
];

/// The config file of Yarn 2 and later.
pub(crate) const YARNRC: &str = ".yarnrc.yml";

/// The file that lists the members of a pnpm workspace.
pub(crate) const PNPM_WORKSPACE: &str = "pnpm-workspace.yaml";

impl Manager {
    /// The package manager of the workspace in `path`: the one that
    /// `packageManager` of its `package.json` names, or else the one whose
    /// files are there, or else npm.
    pub(crate) fn of(sys: &dyn Sys, root: &Path, path: &str, package: Option<&Package>) -> Self {
        if let Some(manager) = package
            .and_then(|package| package.package_manager.as_deref())
            .and_then(Self::named)
        {
            return manager;
        }
        let there = |name: &str| exists(sys, root, &folder::join(path, name));
        if there("pnpm-lock.yaml") || there(PNPM_WORKSPACE) {
            Self::Pnpm
        } else if there("bun.lock") || there("bun.lockb") {
            Self::Bun
        } else if there("yarn.lock") {
            let lockfile = sys
                .read(&root.join(folder::join(path, "yarn.lock")))
                .unwrap_or_default();
            if String::from_utf8_lossy(&lockfile).contains("__metadata:") {
                Self::YarnBerry
            } else {
                Self::YarnClassic
            }
        } else if there(YARNRC) {
            Self::YarnBerry
        } else {
            Self::Npm
        }
    }

    /// The manager that a `packageManager` field names, such as
    /// `yarn@1.22.22`.
    fn named(field: &str) -> Option<Self> {
        let (name, version) = field.split_once('@').unwrap_or((field, ""));
        match name {
            "npm" => Some(Self::Npm),
            "pnpm" => Some(Self::Pnpm),
            "bun" => Some(Self::Bun),
            "yarn" if version.starts_with("1.") => Some(Self::YarnClassic),
            "yarn" => Some(Self::YarnBerry),
            _ => None,
        }
    }

    /// The program, such as `pnpm`.
    pub(crate) const fn program(self) -> &'static str {
        match self {
            Self::Npm => "npm",
            Self::Pnpm => "pnpm",
            Self::YarnClassic | Self::YarnBerry => "yarn",
            Self::Bun => "bun",
        }
    }

    /// The lockfiles that the manager writes, the one it reads first first.
    pub(crate) const fn lockfiles(self) -> &'static [&'static str] {
        match self {
            Self::Npm => &["npm-shrinkwrap.json", "package-lock.json"],
            Self::Pnpm => &["pnpm-lock.yaml"],
            Self::YarnClassic | Self::YarnBerry => &["yarn.lock"],
            Self::Bun => &["bun.lock", "bun.lockb"],
        }
    }

    /// The root files of a workspace that a build needs, besides its
    /// lockfile, when they are there.
    pub(crate) const fn root_files(self) -> &'static [&'static str] {
        match self {
            Self::Npm => &[MANIFEST, ".npmrc"],
            Self::Pnpm => &[MANIFEST, PNPM_WORKSPACE, ".npmrc", ".pnpmfile.cjs"],
            Self::YarnClassic => &[MANIFEST, ".yarnrc", ".npmrc"],
            Self::YarnBerry => &[MANIFEST, YARNRC],
            Self::Bun => &[MANIFEST, "bunfig.toml", ".npmrc"],
        }
    }

    /// The command that installs the dependencies of a workspace, with or
    /// without a lockfile. With one, the install never changes it.
    pub(crate) const fn install(self, locked: bool) -> &'static str {
        match (self, locked) {
            (Self::Npm, true) => "npm ci",
            (Self::Npm, false) => "npm install",
            (Self::Pnpm, true) => "pnpm install --frozen-lockfile",
            (Self::Pnpm, false) => "pnpm install",
            (Self::YarnClassic, true) => "yarn install --frozen-lockfile",
            (Self::YarnBerry, true) => "yarn install --immutable",
            (Self::YarnClassic | Self::YarnBerry, false) => "yarn install",
            (Self::Bun, true) => "bun install --frozen-lockfile",
            (Self::Bun, false) => "bun install",
        }
    }

    /// The folders outside the repository that keep the downloads of the
    /// manager between CI runs.
    pub(crate) const fn keep(self) -> &'static [&'static str] {
        match self {
            Self::Npm => &["~/.npm"],
            Self::Pnpm => &["~/.local/share/pnpm", "~/.cache/pnpm"],
            Self::YarnClassic => &["~/.cache/yarn"],
            Self::YarnBerry => &["~/.yarn/berry/cache"],
            Self::Bun => &["~/.bun/install/cache"],
        }
    }

    /// The tools that a script reads.
    pub(crate) const fn tools(self) -> &'static [&'static str] {
        match self {
            Self::Npm => &["node", "npm"],
            Self::Pnpm => &["node", "pnpm"],
            Self::YarnClassic | Self::YarnBerry => &["node", "yarn"],
            Self::Bun => &["node", "bun"],
        }
    }

    /// The command that runs `script`, with `arguments` for it when there
    /// are any.
    pub(crate) fn run(self, script: &str, arguments: &str) -> String {
        let program = self.program();
        match (self, arguments.is_empty()) {
            (_, true) => format!("{program} run {script}"),
            (Self::Npm, false) => format!("{program} run {script} -- {arguments}"),
            (_, false) => format!("{program} run {script} {arguments}"),
        }
    }
}

/// What the install of a Yarn 2 workspace makes: `node_modules` when
/// `.yarnrc.yml` sets `nodeLinker` to `node-modules` or `pnpm`, and else
/// `.pnp.cjs`, and the program of Yarn that `yarnPath` names.
pub(crate) struct Berry {
    /// The file or folder that the install makes.
    pub(crate) made: &'static str,
    /// `yarnPath`, from the folder of the workspace.
    pub(crate) yarn_path: Option<String>,
}

impl Berry {
    /// The settings of `.yarnrc.yml` in `path`.
    pub(crate) fn read(sys: &dyn Sys, root: &Path, path: &str) -> Self {
        let text = sys
            .read(&root.join(folder::join(path, YARNRC)))
            .unwrap_or_default();
        let nodes = tree::parse(&String::from_utf8_lossy(&text));
        let value = |name| tree::find(&nodes, name).and_then(|node| node.value.clone());
        let made = match value("nodeLinker").as_deref() {
            Some("node-modules" | "pnpm") => "node_modules",
            _ => ".pnp.cjs",
        };
        Self {
            made,
            yarn_path: value("yarnPath"),
        }
    }
}

/// Whether a file or folder is at `path` from `root`. A path that it cannot
/// look at counts as there, so the read of it fails with its own error.
pub(crate) fn exists(sys: &dyn Sys, root: &Path, path: &str) -> bool {
    sys.metadata(&root.join(path))
        .map_or(true, |metadata| metadata.is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn package_manager_names_the_manager_and_the_yarn_of_its_version() {
        assert_eq!(Manager::named("pnpm@9.15.0"), Some(Manager::Pnpm));
        assert_eq!(Manager::named("yarn@1.22.22"), Some(Manager::YarnClassic));
        assert_eq!(
            Manager::named("yarn@4.5.0+sha512.ab"),
            Some(Manager::YarnBerry)
        );
        assert_eq!(Manager::named("bun@1.3.10"), Some(Manager::Bun));
        assert_eq!(Manager::named("deno@2"), None);
    }

    #[test]
    fn only_npm_parts_the_arguments_of_a_script_with_two_dashes() {
        assert_eq!(Manager::Npm.run("test", ""), "npm run test");
        assert_eq!(
            Manager::Npm.run("test", "--shard=1/2"),
            "npm run test -- --shard=1/2"
        );
        assert_eq!(
            Manager::Pnpm.run("test", "--shard=1/2"),
            "pnpm run test --shard=1/2"
        );
        assert_eq!(Manager::YarnBerry.run("build", ""), "yarn run build");
        assert_eq!(
            Manager::Bun.run("test", "--shard=1/2"),
            "bun run test --shard=1/2"
        );
    }
}
