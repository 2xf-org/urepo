//! The question `find`: the crates of a repository, their workspaces, and
//! their links.

use std::collections::{BTreeMap, BTreeSet};

use urepo_api::path as folder;
use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundLink, FoundProject, ManifestFailure, Workspace,
};
use urepo_sys::{Error, Sys};

use crate::lock::Lock;
use crate::manifest::{Inheritable, Manifest};

/// The manifest of a crate or a workspace.
pub(crate) const MANIFEST: &str = "Cargo.toml";

/// The lockfile of a workspace.
const LOCKFILE: &str = "Cargo.lock";

/// The root files of a workspace that a build reads, when they are there.
const ROOT_FILES: [&str; 6] = [
    MANIFEST,
    LOCKFILE,
    "rust-toolchain.toml",
    "rust-toolchain",
    ".cargo/config.toml",
    ".cargo/config",
];

/// The folders that a CI job keeps between runs: the downloads of Cargo, and
/// `target` in the folder of the workspace.
const KEEP: [&str; 4] = [
    "~/.cargo/registry/index",
    "~/.cargo/registry/cache",
    "~/.cargo/git/db",
    "target",
];

/// A folder whose `Cargo.toml` cannot be read, with why.
type Failures = BTreeMap<String, ManifestFailure>;

/// Answers `find` for the folders of `question`. A manifest that cannot be
/// read gives a crate with its failure, and no links.
pub(crate) fn find(sys: &dyn Sys, question: &FindQuestion) -> Result<FindAnswer, ExtensionError> {
    let (manifests, failures) = manifests(sys, question)?;
    if manifests.is_empty() && failures.is_empty() {
        return Ok(FindAnswer::default());
    }
    let mut read: Vec<String> = manifests
        .keys()
        .chain(failures.keys())
        .map(|crate_folder| folder::join(crate_folder, MANIFEST))
        .collect();
    let members = members(&question.folders, &manifests, &failures)?;
    let mut workspaces: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (crate_folder, manifest) in &manifests {
        if manifest.package.is_some() {
            let root = workspace_of(crate_folder, manifest, &members);
            workspaces.entry(root).or_default().push(crate_folder);
        }
    }
    for crate_folder in failures.keys() {
        let root = member_of(crate_folder, &members);
        workspaces.entry(root).or_default().push(crate_folder);
    }
    let mut answer = FindAnswer::default();
    for (root, crates) in &workspaces {
        let workspace = workspace(sys, question, root, crates.len() > 1);
        let lock = match &workspace.lockfile {
            Some(lockfile) => {
                let path = folder::join(root, lockfile);
                read.push(path.clone());
                read_text(sys, question, &path)?.and_then(|text| Lock::parse(&text))
            }
            None => None,
        };
        for crate_folder in crates {
            let found = match manifests.get(*crate_folder) {
                Some(manifest) => FoundProject {
                    path: (*crate_folder).to_owned(),
                    workspace: root.clone(),
                    needs: links(crate_folder, manifest, &manifests, &failures, root),
                    locked: lock.as_ref().and_then(|lock| locked(lock, manifest)),
                    failure: None,
                },
                None => FoundProject {
                    path: (*crate_folder).to_owned(),
                    workspace: root.clone(),
                    needs: Vec::new(),
                    locked: None,
                    failure: failures.get(*crate_folder).cloned(),
                },
            };
            answer.projects.push(found);
        }
        answer.workspaces.push(workspace);
    }
    answer
        .projects
        .sort_by(|left, right| left.path.cmp(&right.path));
    read.sort();
    answer.read = read;
    Ok(answer)
}

/// The manifest of each folder of `question` that has one, and why each
/// manifest that cannot be read cannot.
fn manifests(
    sys: &dyn Sys,
    question: &FindQuestion,
) -> Result<(BTreeMap<String, Manifest>, Failures), ExtensionError> {
    let mut manifests = BTreeMap::new();
    let mut failures = Failures::new();
    for crate_folder in &question.folders {
        let path = folder::join(crate_folder, MANIFEST);
        let text = match read_text(sys, question, &path) {
            Ok(Some(text)) => text,
            Ok(None) => continue,
            Err(error) => {
                let failure = ManifestFailure::from_message(&error.to_string());
                failures.insert(crate_folder.clone(), failure);
                continue;
            }
        };
        match toml_edit::de::from_str::<Manifest>(&text) {
            Ok(manifest) => {
                manifests.insert(crate_folder.clone(), manifest);
            }
            Err(error) => {
                let failure = ManifestFailure {
                    error: format!("{path} cannot be read: {}", error.to_string().trim_end()),
                    fix: format!("correct {path}"),
                };
                failures.insert(crate_folder.clone(), failure);
            }
        }
    }
    Ok((manifests, failures))
}

/// The text of the file `path`, from the root, or `None` when it is not
/// there.
fn read_text(
    sys: &dyn Sys,
    question: &FindQuestion,
    path: &str,
) -> Result<Option<String>, ExtensionError> {
    match sys.read(&question.root.join(path)) {
        Ok(bytes) => Ok(Some(String::from_utf8_lossy(&bytes).into_owned())),
        Err(Error::NotFound { .. }) => Ok(None),
        Err(error) => Err(ExtensionError::new(format!(
            "cannot read {path}: {error}\n  fix: give urepo the right to read {path}"
        ))),
    }
}

/// The members of each workspace root, by the folder of the root: what
/// `members` names less what `exclude` names, the root when it is a crate,
/// and each crate below the root that a member names by `path`.
fn members(
    folders: &[String],
    manifests: &BTreeMap<String, Manifest>,
    failures: &Failures,
) -> Result<BTreeMap<String, BTreeSet<String>>, ExtensionError> {
    let mut all = BTreeMap::new();
    for (root, manifest) in manifests {
        let Some(table) = &manifest.workspace else {
            continue;
        };
        let wrong = |reason: String| {
            let path = folder::join(root, MANIFEST);
            ExtensionError::new(format!(
                "[workspace] in {path}: {reason}\n  fix: correct [workspace] in {path}"
            ))
        };
        let from_root = |paths: &[String]| -> Result<Vec<String>, ExtensionError> {
            paths
                .iter()
                .map(|path| {
                    folder::resolve(root, path)
                        .ok_or_else(|| wrong(format!("{path} is outside the repository")))
                })
                .collect()
        };
        let globs = from_root(&table.members)?;
        let excluded = from_root(&table.exclude)?;
        let is_excluded = |crate_folder: &str| {
            excluded
                .iter()
                .any(|path| folder::inside(crate_folder, path))
        };
        let mut found: BTreeSet<String> = folder::members(".", folders, &globs, &[])
            .map_err(wrong)?
            .into_iter()
            .filter(|crate_folder| {
                manifests.contains_key(crate_folder) || failures.contains_key(crate_folder)
            })
            .filter(|crate_folder| !is_excluded(crate_folder))
            .collect();
        if manifest.package.is_some() {
            found.insert(root.clone());
        }
        let mut queue: Vec<String> = found.iter().cloned().collect();
        while let Some(member) = queue.pop() {
            let Some(manifest) = manifests.get(&member) else {
                continue;
            };
            for target in path_dependencies(&member, manifest, manifests, root) {
                if folder::inside(&target, root)
                    && !is_excluded(&target)
                    && manifests.contains_key(&target)
                    && found.insert(target.clone())
                {
                    queue.push(target);
                }
            }
        }
        all.insert(root.clone(), found);
    }
    Ok(all)
}

/// The folder of the workspace of the crate in `crate_folder`: the root that
/// `package.workspace` names, else the nearest root above it that has it as
/// a member, else another root that has it as a member, else its own folder.
fn workspace_of(
    crate_folder: &str,
    manifest: &Manifest,
    members: &BTreeMap<String, BTreeSet<String>>,
) -> String {
    if manifest.workspace.is_some() {
        return crate_folder.to_owned();
    }
    let named = manifest
        .package
        .as_ref()
        .and_then(|package| package.workspace.as_deref())
        .and_then(|path| folder::resolve(crate_folder, path))
        .filter(|root| members.contains_key(root));
    if let Some(root) = named {
        return root;
    }
    member_of(crate_folder, members)
}

/// The folder of the workspace that has the crate in `crate_folder` as a
/// member: the nearest root above it, else another root, else its own
/// folder.
fn member_of(crate_folder: &str, members: &BTreeMap<String, BTreeSet<String>>) -> String {
    let has = |root: &String| members[root].contains(crate_folder);
    let mut above = crate_folder.to_owned();
    while above != "." {
        above = match above.rsplit_once('/') {
            Some((parent, _)) => parent.to_owned(),
            None => ".".to_owned(),
        };
        if members.contains_key(&above) && has(&above) {
            return above;
        }
    }
    members
        .keys()
        .find(|root| has(root))
        .cloned()
        .unwrap_or_else(|| crate_folder.to_owned())
}

/// The folders that the dependencies of the crate in `crate_folder` name by
/// `path`, directly or through `[workspace.dependencies]` of `root`.
fn path_dependencies(
    crate_folder: &str,
    manifest: &Manifest,
    manifests: &BTreeMap<String, Manifest>,
    root: &str,
) -> Vec<String> {
    let inherited = manifests
        .get(root)
        .and_then(|root_manifest| root_manifest.workspace.as_ref());
    manifest
        .dependencies()
        .into_iter()
        .filter_map(|(name, dependency)| {
            if dependency.inherited() {
                let path = inherited?.dependencies.get(name)?.path()?;
                folder::resolve(root, path)
            } else {
                folder::resolve(crate_folder, dependency.path()?)
            }
        })
        .collect()
}

/// The links of the crate in `crate_folder`: each crate that a dependency of
/// any kind names by `path`, also one whose manifest cannot be read.
fn links(
    crate_folder: &str,
    manifest: &Manifest,
    manifests: &BTreeMap<String, Manifest>,
    failures: &Failures,
    root: &str,
) -> Vec<FoundLink> {
    let from = folder::join(crate_folder, MANIFEST);
    let targets: BTreeSet<String> = path_dependencies(crate_folder, manifest, manifests, root)
        .into_iter()
        .filter(|target| target != crate_folder)
        .filter(|target| {
            failures.contains_key(target)
                || manifests
                    .get(target)
                    .is_some_and(|needed| needed.package.is_some())
        })
        .collect();
    targets
        .into_iter()
        .map(|path| FoundLink {
            path,
            from: from.clone(),
            only_tests: false,
        })
        .collect()
}

/// What stands for the locked crates of the crate of `manifest`.
fn locked(lock: &Lock, manifest: &Manifest) -> Option<String> {
    let package = manifest.package.as_ref()?;
    let version = match &package.version {
        Some(Inheritable::Value(version)) => Some(version.as_str()),
        Some(Inheritable::Inherited(_)) | None => None,
    };
    lock.locked(&package.name, version)
}

/// The workspace in the folder `root`, with the root files that it has. A
/// workspace of more than one crate holds the manifest of each other member
/// as a stub.
fn workspace(sys: &dyn Sys, question: &FindQuestion, root: &str, shared: bool) -> Workspace {
    let files: Vec<String> = ROOT_FILES
        .iter()
        .filter(|file| {
            let full = question.root.join(folder::join(root, file));
            sys.metadata(&full).is_ok_and(|metadata| metadata.is_some())
        })
        .map(|file| (*file).to_owned())
        .collect();
    Workspace {
        path: root.to_owned(),
        lockfile: files
            .iter()
            .any(|file| file == LOCKFILE)
            .then(|| LOCKFILE.to_owned()),
        files,
        stub: if shared {
            vec![MANIFEST.to_owned()]
        } else {
            Vec::new()
        },
        empty: Vec::new(),
        keep: KEEP.map(str::to_owned).to_vec(),
        install: None,
        made: Vec::new(),
    }
}
