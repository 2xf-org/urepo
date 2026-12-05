//! `Cargo.lock`: the locked crates that each member of a workspace uses.

use std::collections::BTreeSet;

use serde::Deserialize;

/// A `Cargo.lock` of a form that the extension knows.
#[derive(Debug)]
pub(crate) struct Lock {
    packages: Vec<LockedPackage>,
}

/// The top of a `Cargo.lock`.
#[derive(Debug, Deserialize)]
struct LockFile {
    version: Option<u32>,
    #[serde(default)]
    package: Vec<LockedPackage>,
}

/// One `[[package]]` of a `Cargo.lock`.
#[derive(Debug, Deserialize)]
struct LockedPackage {
    name: String,
    version: String,
    /// The registry or git source, or `None` for a crate of the repository.
    source: Option<String>,
    checksum: Option<String>,
    #[serde(default)]
    dependencies: Vec<String>,
}

impl Lock {
    /// The lock in `text`, or `None` when it is of a form that the extension
    /// does not know: not TOML, or of a version other than 3 and 4.
    pub(crate) fn parse(text: &str) -> Option<Self> {
        let file: LockFile = toml_edit::de::from_str(text).ok()?;
        matches!(file.version, Some(3 | 4)).then_some(Self {
            packages: file.package,
        })
    }

    /// What stands for the locked crates that the crate `name` of the
    /// repository uses: a hash of each crate of a registry or of git that it
    /// reaches through every kind of dependency. `version` picks the entry
    /// when two crates of the repository have the name.
    ///
    /// `None` when the lock cannot tell: the crate has no entry, or an edge
    /// names no entry or more than one.
    pub(crate) fn locked(&self, name: &str, version: Option<&str>) -> Option<String> {
        let seen = self.reached(name, version)?;
        let mut lines: Vec<String> = seen
            .iter()
            .map(|index| &self.packages[*index])
            .filter_map(|package| {
                let source = package.source.as_deref()?;
                let checksum = package.checksum.as_deref().unwrap_or("");
                Some(format!(
                    "{} {} {source} {checksum}\n",
                    package.name, package.version
                ))
            })
            .collect();
        lines.sort();
        Some(blake3::hash(lines.concat().as_bytes()).to_hex().to_string())
    }

    /// The names of the crates of the repository, such as one that
    /// `[patch]` names, that the crate `name` of the repository reaches
    /// through every kind of dependency, itself left out. `None` when the
    /// lock cannot tell, as for [`locked`](Self::locked).
    pub(crate) fn local(&self, name: &str, version: Option<&str>) -> Option<BTreeSet<String>> {
        let start = self.member(name, version)?;
        let seen = self.reached(name, version)?;
        Some(
            seen.into_iter()
                .filter(|index| *index != start)
                .map(|index| &self.packages[index])
                .filter(|package| package.source.is_none())
                .map(|package| package.name.clone())
                .collect(),
        )
    }

    /// The index of each entry that the crate `name` of the repository
    /// reaches, itself included.
    fn reached(&self, name: &str, version: Option<&str>) -> Option<BTreeSet<usize>> {
        let start = self.member(name, version)?;
        let mut seen = BTreeSet::from([start]);
        let mut queue = vec![start];
        while let Some(index) = queue.pop() {
            for edge in &self.packages[index].dependencies {
                let next = self.resolve(edge)?;
                if seen.insert(next) {
                    queue.push(next);
                }
            }
        }
        Some(seen)
    }

    /// The entry of the crate `name` of the repository.
    fn member(&self, name: &str, version: Option<&str>) -> Option<usize> {
        let local: Vec<usize> = (0..self.packages.len())
            .filter(|index| {
                let package = &self.packages[*index];
                package.source.is_none() && package.name == name
            })
            .collect();
        match local.as_slice() {
            [only] => Some(*only),
            _ => {
                let version = version?;
                let matching: Vec<usize> = local
                    .into_iter()
                    .filter(|index| self.packages[*index].version == version)
                    .collect();
                one(&matching)
            }
        }
    }

    /// The one entry that `edge` names: `name`, `name version`, or
    /// `name version (source)`.
    fn resolve(&self, edge: &str) -> Option<usize> {
        let (head, source) = match edge.split_once(" (") {
            Some((head, rest)) => (head, Some(rest.strip_suffix(')')?)),
            None => (edge, None),
        };
        let mut words = head.split_whitespace();
        let name = words.next()?;
        let version = words.next();
        let matching: Vec<usize> = (0..self.packages.len())
            .filter(|index| {
                let package = &self.packages[*index];
                package.name == name
                    && version.is_none_or(|version| package.version == version)
                    && source.is_none_or(|source| package.source.as_deref() == Some(source))
            })
            .collect();
        one(&matching)
    }
}

/// The only index of `indexes`.
fn one(indexes: &[usize]) -> Option<usize> {
    match indexes {
        [only] => Some(*only),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const REGISTRY: &str = "registry+https://github.com/rust-lang/crates.io-index";

    /// A lock of the crates `app`, `api`, and `cli` of the repository, and
    /// the registry crates `serde`, `log`, and `clap`.
    fn lock(log_checksum: &str) -> String {
        format!(
            r#"version = 4

[[package]]
name = "api"
version = "0.1.0"
dependencies = ["log", "serde"]

[[package]]
name = "app"
version = "0.1.0"
dependencies = ["api"]

[[package]]
name = "clap"
version = "4.5.0"
source = "{REGISTRY}"
checksum = "c1"

[[package]]
name = "cli"
version = "0.1.0"
dependencies = ["clap"]

[[package]]
name = "log"
version = "0.4.0"
source = "{REGISTRY}"
checksum = "{log_checksum}"

[[package]]
name = "serde"
version = "1.0.0"
source = "{REGISTRY}"
checksum = "s1"
"#
        )
    }

    fn locked(text: &str, name: &str) -> Option<String> {
        Lock::parse(text).unwrap().locked(name, None)
    }

    #[test]
    fn a_bump_changes_only_the_crates_that_reach_it() {
        let before = lock("l1");
        let after = lock("l2");
        assert_ne!(locked(&before, "app"), locked(&after, "app"));
        assert_ne!(locked(&before, "api"), locked(&after, "api"));
        assert_eq!(locked(&before, "cli"), locked(&after, "cli"));
        assert!(locked(&before, "cli").is_some());
    }

    #[test]
    fn a_lock_of_an_unknown_form_cannot_tell() {
        assert!(Lock::parse("[[package]]\nname = \"a\"\nversion = \"1\"\n").is_none());
        assert!(Lock::parse("version = 2\n").is_none());
        assert!(Lock::parse("version = [\n").is_none());
        assert!(Lock::parse("version = 3\n").is_some());
    }

    #[test]
    fn a_crate_without_an_entry_cannot_tell() {
        assert_eq!(locked(&lock("l1"), "gone"), None);
    }

    #[test]
    fn an_edge_that_names_no_entry_or_two_cannot_tell() {
        let missing = lock("l1").replace("dependencies = [\"clap\"]", "dependencies = [\"nope\"]");
        assert_eq!(locked(&missing, "cli"), None);
        let two = format!(
            "{}\n[[package]]\nname = \"clap\"\nversion = \"3.0.0\"\nsource = \"{REGISTRY}\"\nchecksum = \"c3\"\n",
            lock("l1")
        );
        assert_eq!(locked(&two, "cli"), None);
        let named = two.replace(
            "dependencies = [\"clap\"]",
            "dependencies = [\"clap 3.0.0\"]",
        );
        assert!(locked(&named, "cli").is_some());
        let sourced = two.replace(
            "dependencies = [\"clap\"]",
            &format!("dependencies = [\"clap 4.5.0 ({REGISTRY})\"]"),
        );
        assert_eq!(locked(&sourced, "cli"), locked(&lock("l1"), "cli"));
    }

    #[test]
    fn two_crates_of_one_name_are_told_apart_by_version() {
        let text = "version = 3\n\n[[package]]\nname = \"a\"\nversion = \"1.0.0\"\n\n[[package]]\nname = \"a\"\nversion = \"2.0.0\"\n";
        let lock = Lock::parse(text).unwrap();
        assert_eq!(lock.locked("a", None), None);
        assert!(lock.locked("a", Some("2.0.0")).is_some());
    }

    /// A small random number generator, so each seed gives one lock.
    struct Numbers(u64);

    impl Numbers {
        fn below(&mut self, bound: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            usize::try_from(self.0 % bound as u64).unwrap()
        }
    }

    /// A random lock of `crates` crates of the repository and `registry`
    /// registry crates, with edges only to later entries, so it has no cycle.
    /// Each entry is (name, source, edges), and the checksum of a registry
    /// crate is `checksums[index]`.
    fn generated(numbers: &mut Numbers) -> Vec<(String, bool, Vec<usize>)> {
        let crates = 1 + numbers.below(5);
        let registry = 1 + numbers.below(8);
        let total = crates + registry;
        (0..total)
            .map(|index| {
                let name = format!("p{index}");
                let edges = (index + 1..total)
                    .filter(|_| numbers.below(4) == 0)
                    .collect();
                (name, index >= crates, edges)
            })
            .collect()
    }

    fn written(entries: &[(String, bool, Vec<usize>)], checksums: &[usize]) -> String {
        let mut text = String::from("version = 4\n");
        for (index, (name, remote, edges)) in entries.iter().enumerate() {
            let dependencies: Vec<String> = edges
                .iter()
                .map(|edge| format!("\"{}\"", entries[*edge].0))
                .collect();
            text.push_str(&format!(
                "\n[[package]]\nname = \"{name}\"\nversion = \"1.0.0\"\ndependencies = [{}]\n",
                dependencies.join(", ")
            ));
            if *remote {
                text.push_str(&format!(
                    "source = \"{REGISTRY}\"\nchecksum = \"{}\"\n",
                    checksums[index]
                ));
            }
        }
        text
    }

    /// The entries that `start` reaches, found by growing a set until it
    /// stops changing.
    fn reached(entries: &[(String, bool, Vec<usize>)], start: usize) -> BTreeSet<usize> {
        let mut set = BTreeSet::from([start]);
        loop {
            let grown: BTreeSet<usize> = set
                .iter()
                .flat_map(|index| entries[*index].2.iter().copied())
                .chain(set.iter().copied())
                .collect();
            if grown == set {
                return set;
            }
            set = grown;
        }
    }

    #[test]
    fn over_many_seeds_a_bump_changes_exactly_the_crates_that_reach_it() {
        for seed in 1..=300_u64 {
            let mut numbers = Numbers(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
            let entries = generated(&mut numbers);
            let checksums = vec![0; entries.len()];
            let remote: Vec<usize> = (0..entries.len()).filter(|i| entries[*i].1).collect();
            let bumped = remote[numbers.below(remote.len())];
            let mut changed = checksums.clone();
            changed[bumped] = 1;
            let before = Lock::parse(&written(&entries, &checksums)).unwrap();
            let after = Lock::parse(&written(&entries, &changed)).unwrap();
            for (index, (name, is_remote, _)) in entries.iter().enumerate() {
                if *is_remote {
                    continue;
                }
                let old = before.locked(name, None);
                let new = after.locked(name, None);
                assert!(old.is_some(), "seed {seed}: {name} has an entry");
                let reaches = reached(&entries, index).contains(&bumped);
                assert_eq!(
                    old != new,
                    reaches,
                    "seed {seed}: {name} changes exactly when it reaches p{bumped}"
                );
            }
        }
    }
}
