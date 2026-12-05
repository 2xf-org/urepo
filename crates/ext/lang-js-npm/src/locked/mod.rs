//! What stands for the locked packages that a member uses: the packages that
//! its entry in the lockfile reaches through every kind of edge, with those
//! of the root of the workspace. A form of lockfile that it does not know,
//! or an entry that is not there, means that it cannot tell.

mod bun;
mod npm;
mod pnpm;
mod walk;
mod yarn;

use crate::locked::bun::BunLock;
use crate::locked::npm::NpmLock;
use crate::locked::pnpm::PnpmLock;
use crate::locked::yarn::BerryLock;

/// A lockfile that it can read.
#[derive(Debug)]
pub(crate) enum Lockfile {
    /// `package-lock.json` or `npm-shrinkwrap.json`.
    Npm(NpmLock),
    /// `pnpm-lock.yaml`.
    Pnpm(PnpmLock),
    /// The `yarn.lock` of Yarn 2 or later.
    Berry(BerryLock),
    /// `bun.lock`.
    Bun(BunLock),
}

impl Lockfile {
    /// The lockfile `name` with the content `text`, or `None` when it
    /// cannot read that form.
    pub(crate) fn parse(name: &str, text: &str) -> Option<Self> {
        match name {
            "package-lock.json" | "npm-shrinkwrap.json" => NpmLock::parse(text).map(Self::Npm),
            "pnpm-lock.yaml" => PnpmLock::parse(text).map(Self::Pnpm),
            "yarn.lock" => BerryLock::parse(text).map(Self::Berry),
            "bun.lock" => BunLock::parse(text).map(Self::Bun),
            _ => None,
        }
    }

    /// What stands for the locked packages of the member in `member`, from
    /// the folder of the lockfile, or `None` when it cannot tell.
    pub(crate) fn fingerprint(&self, member: &str) -> Option<String> {
        match self {
            Self::Npm(lock) => lock.fingerprint(member),
            Self::Pnpm(lock) => lock.fingerprint(member),
            Self::Berry(lock) => lock.fingerprint(member),
            Self::Bun(lock) => lock.fingerprint(member),
        }
    }
}
