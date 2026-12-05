//! The walk from the entries of a member through every edge of a lockfile,
//! and what stands for the packages that it reaches.

use std::collections::BTreeSet;


/// What one entry of a lockfile gives the walk.
pub(crate) struct Step<N> {
    /// What names the locked package, such as its name, version, and
    /// checksum, or `None` for a member of the workspace.
    pub(crate) package: Option<String>,
    /// The entries that it depends on.
    pub(crate) next: Vec<N>,
}

/// The locked packages that the entries `starts` reach, through `step`.
/// `None` when `step` cannot tell for one entry that the walk reaches.
pub(crate) fn walk<N: Ord + Clone>(
    starts: Vec<N>,
    mut step: impl FnMut(&N) -> Option<Step<N>>,
) -> Option<BTreeSet<String>> {
    let mut seen: BTreeSet<N> = BTreeSet::new();
    let mut waiting = starts;
    let mut packages = BTreeSet::new();
    while let Some(entry) = waiting.pop() {
        if !seen.insert(entry.clone()) {
            continue;
        }
        let Step { package, next } = step(&entry)?;
        packages.extend(package);
        waiting.extend(next);
    }
    Some(packages)
}

/// What stands for `packages` under the settings `shared` of the whole
/// lockfile: the BLAKE3 hash of both, in hex.
pub(crate) fn fingerprint(shared: &str, packages: &BTreeSet<String>) -> String {
    let mut hasher = blake3::Hasher::new();
    hasher.update(shared.as_bytes());
    for package in packages {
        hasher.update(b"\n");
        hasher.update(package.as_bytes());
    }
    hasher.finalize().to_hex().to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(entry: &u8) -> Option<Step<u8>> {
        match entry {
            0 => Some(Step {
                package: None,
                next: vec![1, 2],
            }),
            1 => Some(Step {
                package: Some("one@1".to_owned()),
                next: vec![2, 0],
            }),
            2 => Some(Step {
                package: Some("two@2".to_owned()),
                next: Vec::new(),
            }),
            _ => None,
        }
    }

    #[test]
    fn the_walk_reaches_each_package_one_time_through_a_cycle() {
        let packages = walk(vec![0], graph).unwrap();
        assert_eq!(packages.into_iter().collect::<Vec<_>>(), ["one@1", "two@2"]);
    }

    #[test]
    fn an_entry_that_is_not_there_means_the_walk_cannot_tell() {
        assert_eq!(walk(vec![0, 9], graph), None);
    }

    #[test]
    fn the_fingerprint_changes_with_a_package_and_with_the_shared_settings() {
        let packages = walk(vec![0], graph).unwrap();
        let first = fingerprint("", &packages);
        assert_eq!(first.len(), 64);
        assert_ne!(first, fingerprint("overrides", &packages));
        assert_ne!(first, fingerprint("", &walk(vec![2], graph).unwrap()));
    }
}
