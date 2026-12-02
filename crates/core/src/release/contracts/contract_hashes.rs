//! Contracts between projects released separately: the contract hash, the
//! gate *contract* of one project against what is live for its peers, and
//! the projects contracts bind together.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Mutex;

use serde::Serialize;
use urepo_sys::Sys;

use crate::graph::Graph;
use crate::key::{PathSelector, canonical};
use crate::model::{Commit, Contract, ContractName, InstanceName, ProjectName};
use crate::model::{Hash, relative_path};
use crate::release::capabilities::capabilities::Reach;
use crate::release::release_error::ReleaseError;

/// Contract hashes already computed during one command, by contract and
/// commit, so a gate evaluated for several instances reads each tree once.
#[derive(Debug, Default)]
pub(crate) struct ContractHashes {
    known: Mutex<BTreeMap<(ContractName, Commit), Hash>>,
}

/// One file of a contract, as its hash document lists it.
#[derive(Serialize)]
struct HashedFile<'a> {
    hash: Hash,
    path: &'a str,
}

/// The document whose BLAKE3 is the contract hash.
#[derive(Serialize)]
struct HashDocument<'a> {
    files: &'a [HashedFile<'a>],
}

impl ContractHashes {
    /// The contract hash of `commit`: the BLAKE3 of the canonical JSON
    /// `{"files": [{"hash", "path"}...]}` of the files `contract.paths`
    /// matches at that commit, sorted by path, each with the BLAKE3 of its
    /// content. A commit with no such file has the hash of an empty list.
    pub(crate) async fn hash(
        &self,
        sys: &dyn Sys,
        capabilities: Reach<'_>,
        contract: &Contract,
        commit: &Commit,
    ) -> Result<Hash, ReleaseError> {
        let key = (contract.name.clone(), commit.clone());
        if let Some(hash) = self.lookup(&key) {
            return Ok(hash);
        }
        let selectors: Vec<PathSelector> = contract
            .paths
            .iter()
            .map(|glob| {
                PathSelector::new(glob).map_err(|reason| ReleaseError::History {
                    reason: format!("`contract.{}.paths` has `{glob}`: {reason}", contract.name),
                })
            })
            .collect::<Result<_, _>>()?;
        let folders = folders(contract);
        let listed = capabilities.history.files(sys, commit, &folders).await?;
        let mut paths: Vec<String> = listed
            .iter()
            .map(|path| relative_path::slashed(path))
            .filter(|path| selectors.iter().any(|selector| selector.selects(path)))
            .collect();
        paths.sort();
        paths.dedup();
        let mut hashes = Vec::with_capacity(paths.len());
        for path in &paths {
            let text = capabilities
                .history
                .file(sys, commit, &PathBuf::from(path))
                .await?
                .unwrap_or_default();
            hashes.push(Hash::of(text.as_bytes()));
        }
        let files: Vec<HashedFile<'_>> = paths
            .iter()
            .zip(hashes)
            .map(|(path, hash)| HashedFile { hash, path })
            .collect();
        let document = canonical::to_string(&HashDocument { files: &files });
        let hash = Hash::of(document.as_bytes());
        self.known
            .lock()
            .expect("no thread panics while it holds the hashes")
            .insert(key, hash);
        Ok(hash)
    }

    fn lookup(&self, key: &(ContractName, Commit)) -> Option<Hash> {
        self.known
            .lock()
            .expect("no thread panics while it holds the hashes")
            .get(key)
            .copied()
    }
}

/// The contracts that bind `project`.
pub(crate) fn binding<'graph>(
    graph: &'graph Graph,
    project: &ProjectName,
) -> impl Iterator<Item = &'graph Contract> {
    graph
        .workspace()
        .contracts
        .values()
        .filter(move |contract| contract.binds.contains(project))
}

/// The folders that hold every file a contract's globs can match: each
/// glob's path up to its first segment with a wildcard. A glob that starts
/// with a wildcard gives the empty path, the whole repository.
pub(crate) fn folders(contract: &Contract) -> Vec<PathBuf> {
    let folders: BTreeSet<PathBuf> = contract
        .paths
        .iter()
        .map(|glob| PathSelector::fixed_prefix(glob).into())
        .collect();
    folders.into_iter().collect()
}

/// `project` and every project contracts bind to it, directly or not,
/// sorted.
pub(crate) fn bound_together(graph: &Graph, project: &ProjectName) -> BTreeSet<ProjectName> {
    let mut members = BTreeSet::from([project.clone()]);
    let mut pending = vec![project.clone()];
    while let Some(next) = pending.pop() {
        for contract in binding(graph, &next) {
            for bound in &contract.binds {
                if members.insert(bound.clone()) {
                    pending.push(bound.clone());
                }
            }
        }
    }
    members
}

/// One instance of a peer whose live commit disagrees with a release's
/// target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Mismatch {
    /// The contract.
    pub(crate) contract: ContractName,
    /// The peer.
    pub(crate) peer: ProjectName,
    /// The peer's instance, `None` for the unnamed one.
    pub(crate) instance: Option<InstanceName>,
    /// The commit live there.
    pub(crate) live: Commit,
    /// Its contract hash.
    pub(crate) live_hash: Hash,
    /// The contract hash of the release's target.
    pub(crate) target_hash: Hash,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_glob_is_listed_from_the_folder_before_its_first_wildcard() {
        let contract = Contract {
            name: "hub-portal".parse().unwrap(),
            paths: vec![
                "packages/core/src/platform/hub/**".to_owned(),
                "./api/schema.json".to_owned(),
                "**/*.proto".to_owned(),
            ],
            binds: vec!["hub".parse().unwrap(), "portal".parse().unwrap()],
            check: None,
        };
        let folders: Vec<String> = folders(&contract)
            .iter()
            .map(|folder| relative_path::slashed(folder))
            .collect();
        assert_eq!(
            folders,
            ["", "api/schema.json", "packages/core/src/platform/hub"]
        );
    }
}
