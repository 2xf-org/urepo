//! The locked packages of a member in a `package-lock.json` of version 2 or
//! 3.

use std::collections::BTreeMap;

use serde::Deserialize;

use crate::locked::walk::{self, Step};

/// A `package-lock.json` whose `packages` it can read.
#[derive(Debug)]
pub(crate) struct NpmLock {
    packages: BTreeMap<String, Entry>,
}

#[derive(Debug, Deserialize)]
struct File {
    #[serde(rename = "lockfileVersion")]
    version: Option<u32>,
    packages: Option<BTreeMap<String, Entry>>,
}

/// One entry of `packages`, keyed by its folder from the lockfile.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Entry {
    version: Option<String>,
    resolved: Option<String>,
    integrity: Option<String>,
    link: bool,
    dependencies: BTreeMap<String, String>,
    #[serde(rename = "devDependencies")]
    dev_dependencies: BTreeMap<String, String>,
    #[serde(rename = "optionalDependencies")]
    optional_dependencies: BTreeMap<String, String>,
    #[serde(rename = "peerDependencies")]
    peer_dependencies: BTreeMap<String, String>,
    #[serde(rename = "peerDependenciesMeta")]
    peer_meta: BTreeMap<String, PeerMeta>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct PeerMeta {
    optional: bool,
}

const MODULES: &str = "node_modules/";

impl NpmLock {
    /// The lockfile in `text`, or `None` when it is not of version 2 or 3.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let file: File = serde_json::from_str(text).ok()?;
        matches!(file.version, Some(2 | 3)).then_some(())?;
        Some(Self {
            packages: file.packages?,
        })
    }

    /// What stands for the packages that the member in `member`, from the
    /// folder of the lockfile, and the root of the workspace reach.
    pub(crate) fn fingerprint(&self, member: &str) -> Option<String> {
        let member = if member == "." { "" } else { member };
        let packages = walk::walk(vec![member.to_owned(), String::new()], |key| self.step(key))?;
        Some(walk::fingerprint("", &packages))
    }

    fn step(&self, key: &str) -> Option<Step<String>> {
        let entry = self.packages.get(key)?;
        if entry.link {
            return Some(Step {
                package: None,
                next: vec![entry.resolved.clone()?],
            });
        }
        let package = key.contains(MODULES).then(|| {
            let name = key.rsplit_once(MODULES).map_or(key, |(_, name)| name);
            format!(
                "{name}@{} {} {}",
                entry.version.as_deref().unwrap_or_default(),
                entry.resolved.as_deref().unwrap_or_default(),
                entry.integrity.as_deref().unwrap_or_default()
            )
        });
        let optional_peer =
            |name: &&String| entry.peer_meta.get(*name).is_some_and(|meta| meta.optional);
        let mut next = Vec::new();
        let required = entry
            .dependencies
            .keys()
            .chain(entry.dev_dependencies.keys())
            .chain(
                entry
                    .peer_dependencies
                    .keys()
                    .filter(|name| !optional_peer(name)),
            );
        for name in required {
            next.push(self.resolve(key, name)?);
        }
        let optional = entry
            .optional_dependencies
            .keys()
            .chain(entry.peer_dependencies.keys().filter(optional_peer));
        next.extend(optional.filter_map(|name| self.resolve(key, name)));
        Some(Step { package, next })
    }

    /// The entry that `name` means from the entry `key`: the nearest
    /// `node_modules/<name>` from `key` up to the root, as Node finds it.
    fn resolve(&self, key: &str, name: &str) -> Option<String> {
        let mut place = key;
        loop {
            let candidate = if place.is_empty() {
                format!("{MODULES}{name}")
            } else {
                format!("{place}/{MODULES}{name}")
            };
            if self.packages.contains_key(&candidate) {
                return Some(candidate);
            }
            if place.is_empty() {
                return None;
            }
            place = place.rsplit_once('/').map_or("", |(parent, _)| parent);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOCK: &str = r#"{
      "name": "acme", "lockfileVersion": 3, "requires": true,
      "packages": {
        "": {"name": "acme", "workspaces": ["apps/*", "libs/*"], "devDependencies": {"vitest": "^3"}},
        "apps/web": {"name": "@acme/web", "dependencies": {"@acme/ui": "*", "react": "^19"}},
        "libs/ui": {"name": "@acme/ui", "dependencies": {"clsx": "^2"}},
        "libs/other": {"name": "@acme/other", "dependencies": {"left-pad": "^1"}},
        "node_modules/@acme/web": {"resolved": "apps/web", "link": true},
        "node_modules/@acme/ui": {"resolved": "libs/ui", "link": true},
        "node_modules/react": {"version": "19.0.0", "resolved": "https://r/react.tgz", "integrity": "sha512-react", "peerDependencies": {"scheduler": "*"}, "peerDependenciesMeta": {"scheduler": {"optional": true}}},
        "node_modules/clsx": {"version": "2.1.0", "integrity": "sha512-clsx"},
        "libs/other/node_modules/left-pad": {"version": "1.3.0", "integrity": "sha512-pad"},
        "node_modules/vitest": {"version": "3.0.0", "integrity": "sha512-vitest", "dependencies": {"tinyspy": "^3"}},
        "node_modules/vitest/node_modules/tinyspy": {"version": "3.0.2", "integrity": "sha512-spy"}
      }
    }"#;

    fn with(text: &str, from: &str, to: &str) -> NpmLock {
        NpmLock::parse(&text.replace(from, to)).unwrap()
    }

    #[test]
    fn a_member_reaches_its_packages_its_links_and_the_root() {
        let lock = NpmLock::parse(LOCK).unwrap();
        let reached = walk::walk(vec!["apps/web".to_owned(), String::new()], |key| {
            lock.step(key)
        })
        .unwrap();
        let names: Vec<&str> = reached
            .iter()
            .map(|package| package.split(' ').next().unwrap_or_default())
            .collect();
        assert_eq!(
            names,
            [
                "clsx@2.1.0",
                "react@19.0.0",
                "tinyspy@3.0.2",
                "vitest@3.0.0"
            ]
        );
    }

    #[test]
    fn a_bump_changes_only_the_members_that_reach_the_package() {
        let before = NpmLock::parse(LOCK).unwrap();
        let after = with(LOCK, "sha512-pad", "sha512-pad2");
        assert_eq!(
            before.fingerprint("apps/web"),
            after.fingerprint("apps/web")
        );
        assert_ne!(
            before.fingerprint("libs/other"),
            after.fingerprint("libs/other")
        );
        let linked = with(LOCK, "sha512-clsx", "sha512-clsx2");
        assert_ne!(
            before.fingerprint("apps/web"),
            linked.fingerprint("apps/web")
        );
        let root = with(LOCK, "sha512-spy", "sha512-spy2");
        assert_ne!(
            before.fingerprint("libs/other"),
            root.fingerprint("libs/other")
        );
    }

    #[test]
    fn it_cannot_tell_for_version_1_a_missing_member_or_a_missing_package() {
        assert!(NpmLock::parse(r#"{"lockfileVersion": 1, "dependencies": {}}"#).is_none());
        let lock = NpmLock::parse(LOCK).unwrap();
        assert_eq!(lock.fingerprint("apps/gone"), None);
        let broken = with(LOCK, r#""clsx": "^2""#, r#""clsy": "^2""#);
        assert_eq!(broken.fingerprint("libs/ui"), None);
        assert!(broken.fingerprint("libs/other").is_some());
    }

    #[test]
    fn an_outside_folder_whose_packages_are_not_locked_cannot_tell() {
        let lock = with(
            LOCK,
            r#""@acme/ui": "*","#,
            r#""@acme/ui": "*", "design": "file:../design","#,
        );
        let text = LOCK
            .replace(r#""@acme/ui": "*","#, r#""@acme/ui": "*", "design": "file:../design","#)
            .replace(
                r#""libs/ui": {"#,
                r#""../design": {"name": "design", "dependencies": {"motion": "^1"}}, "node_modules/design": {"resolved": "../design", "link": true}, "libs/ui": {"#,
            );
        assert!(lock.fingerprint("apps/web").is_none());
        let lock = NpmLock::parse(&text).unwrap();
        assert_eq!(lock.fingerprint("apps/web"), None);
        assert!(lock.fingerprint("libs/ui").is_some());
    }
}
