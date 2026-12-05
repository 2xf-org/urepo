//! The locked packages of a member in a `pnpm-lock.yaml` of version 9.

use urepo_api::path as folder;

use crate::locked::walk::{self, Step};
use crate::tree::{self, Node};

/// A `pnpm-lock.yaml` of version 9.
#[derive(Debug)]
pub(crate) struct PnpmLock {
    importers: Node,
    packages: Node,
    snapshots: Node,
    /// The text of every other part at the top, such as `overrides` and
    /// `patchedDependencies`, which every member reads.
    shared: String,
}

/// An entry of the lockfile.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Entry {
    /// A member, by its folder from the lockfile, under `importers`.
    Importer(String),
    /// A package with its peers, such as `react-dom@19.0.0(react@19.0.0)`,
    /// under `snapshots`.
    Snapshot(String),
}

/// The kinds of dependency of an importer.
const IMPORTER_KINDS: [&str; 3] = ["dependencies", "devDependencies", "optionalDependencies"];

impl PnpmLock {
    /// The lockfile in `text`, or `None` when it is not of version 9.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let nodes = tree::parse(text);
        let version = tree::find(&nodes, "lockfileVersion")?.value.as_deref()?;
        (version.split('.').next() == Some("9")).then_some(())?;
        let part = |name| tree::find(&nodes, name).cloned().unwrap_or_default();
        let shared = nodes
            .iter()
            .filter(|node| !["importers", "packages", "snapshots"].contains(&node.name().as_str()))
            .map(Node::text)
            .collect();
        Some(Self {
            importers: part("importers"),
            packages: part("packages"),
            snapshots: part("snapshots"),
            shared,
        })
    }

    /// What stands for the packages that the member in `member`, from the
    /// folder of the lockfile, and the root of the workspace reach.
    pub(crate) fn fingerprint(&self, member: &str) -> Option<String> {
        let starts = vec![
            Entry::Importer(member.to_owned()),
            Entry::Importer(".".to_owned()),
        ];
        let packages = walk::walk(starts, |entry| self.step(entry))?;
        Some(walk::fingerprint(&self.shared, &packages))
    }

    fn step(&self, entry: &Entry) -> Option<Step<Entry>> {
        match entry {
            Entry::Importer(path) => {
                let importer = self.importers.child(path)?;
                let mut next = Vec::new();
                for kind in IMPORTER_KINDS {
                    for dependency in importer
                        .child(kind)
                        .into_iter()
                        .flat_map(|kind| &kind.children)
                    {
                        let version = dependency.value_of("version")?;
                        next.push(target(path, &dependency.name(), version)?);
                    }
                }
                Some(Step {
                    package: None,
                    next,
                })
            }
            Entry::Snapshot(key) => {
                let snapshot = self.snapshots.child(key)?;
                let base = key.split_once('(').map_or(key.as_str(), |(base, _)| base);
                let package = self.packages.child(base)?;
                let mut next = Vec::new();
                for dependency in snapshot
                    .child("dependencies")
                    .into_iter()
                    .flat_map(|node| &node.children)
                {
                    next.push(target(
                        ".",
                        &dependency.name(),
                        dependency.value.as_deref()?,
                    )?);
                }
                let optional = snapshot
                    .child("optionalDependencies")
                    .into_iter()
                    .flat_map(|node| &node.children)
                    .filter_map(|dependency| {
                        target(".", &dependency.name(), dependency.value.as_deref()?)
                    })
                    .filter(|entry| match entry {
                        Entry::Snapshot(key) => self.snapshots.child(key).is_some(),
                        Entry::Importer(_) => true,
                    });
                next.extend(optional);
                Some(Step {
                    package: Some(format!("{}{}", snapshot.text(), package.text())),
                    next,
                })
            }
        }
    }
}

/// The entry that a dependency `name` at `version` names from the importer
/// in `from`: another importer for `link:`, or else a snapshot.
fn target(from: &str, name: &str, version: &str) -> Option<Entry> {
    if let Some(path) = version.strip_prefix("link:") {
        return folder::resolve(from, path).map(Entry::Importer);
    }
    let head = version.split('(').next().unwrap_or_default();
    let aliased = head.rfind('@').is_some_and(|at| at > 0) && !version.starts_with("file:");
    Some(Entry::Snapshot(if aliased {
        version.to_owned()
    } else {
        format!("{name}@{version}")
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = "lockfileVersion: '9.0'

settings:
  autoInstallPeers: true

importers:

  .:
    devDependencies:
      vitest:
        specifier: ^3.0.0
        version: 3.0.0

  apps/web:
    dependencies:
      '@acme/ui':
        specifier: workspace:*
        version: link:../../libs/ui
      react-dom:
        specifier: ^19.0.0
        version: 19.0.0(react@19.0.0)

  libs/ui:
    dependencies:
      clsx:
        specifier: ^2.0.0
        version: 2.1.0

  libs/other:
    dependencies:
      pad:
        specifier: npm:left-pad@^1
        version: left-pad@1.3.0

packages:

  clsx@2.1.0:
    resolution: {integrity: sha512-clsx}

  left-pad@1.3.0:
    resolution: {integrity: sha512-pad}

  react-dom@19.0.0:
    resolution: {integrity: sha512-dom}
    peerDependencies:
      react: ^19.0.0

  react@19.0.0:
    resolution: {integrity: sha512-react}

  vitest@3.0.0:
    resolution: {integrity: sha512-vitest}

snapshots:

  clsx@2.1.0: {}

  left-pad@1.3.0: {}

  react-dom@19.0.0(react@19.0.0):
    dependencies:
      react: 19.0.0

  react@19.0.0: {}

  vitest@3.0.0:
    optionalDependencies:
      fsevents: 2.3.3
";

    fn with(from: &str, to: &str) -> PnpmLock {
        PnpmLock::parse(&LOCK.replace(from, to)).unwrap()
    }

    #[test]
    fn a_member_reaches_its_snapshots_its_links_and_the_root() {
        let lock = PnpmLock::parse(LOCK).unwrap();
        let reached = walk::walk(vec![Entry::Importer("apps/web".to_owned())], |entry| {
            lock.step(entry)
        })
        .unwrap();
        let keys: Vec<&str> = reached
            .iter()
            .map(|package| package.lines().next().unwrap_or_default())
            .collect();
        assert_eq!(
            keys,
            [
                "clsx@2.1.0: {}",
                "react-dom@19.0.0(react@19.0.0)",
                "react@19.0.0: {}"
            ]
        );
    }

    #[test]
    fn a_bump_changes_only_the_members_that_reach_the_package() {
        let before = PnpmLock::parse(LOCK).unwrap();
        let after = with("sha512-pad", "sha512-pad2");
        assert_eq!(
            before.fingerprint("apps/web"),
            after.fingerprint("apps/web")
        );
        assert_ne!(
            before.fingerprint("libs/other"),
            after.fingerprint("libs/other")
        );
        let linked = with("sha512-clsx", "sha512-clsx2");
        assert_ne!(
            before.fingerprint("apps/web"),
            linked.fingerprint("apps/web")
        );
        let root = with("sha512-vitest", "sha512-vitest2");
        assert_ne!(
            before.fingerprint("libs/other"),
            root.fingerprint("libs/other")
        );
        let settings = with("autoInstallPeers: true", "autoInstallPeers: false");
        assert_ne!(
            before.fingerprint("libs/ui"),
            settings.fingerprint("libs/ui")
        );
    }

    #[test]
    fn it_cannot_tell_for_another_version_a_missing_member_or_a_missing_package() {
        assert!(PnpmLock::parse(&LOCK.replace("'9.0'", "'6.0'")).is_none());
        let lock = PnpmLock::parse(LOCK).unwrap();
        assert_eq!(lock.fingerprint("apps/gone"), None);
        assert!(lock.fingerprint("libs/ui").is_some());
        let broken = with("  clsx@2.1.0: {}\n", "");
        assert_eq!(broken.fingerprint("libs/ui"), None);
    }
}
