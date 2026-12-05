//! The question `find`: the crates of a repository, their workspaces, and
//! their links.

use std::collections::{BTreeMap, BTreeSet};

use urepo_api::path as folder;
use urepo_api::{
    ExtensionError, FindAnswer, FindQuestion, FoundLink, FoundProject, ManifestFailure, Workspace,
};
use urepo_sys::{Error, Sys};

use serde::Deserialize;

use crate::lock::Lock;
use crate::manifest::{Dependency, FileOrSwitch, Inheritable, Manifest};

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

/// The files of Cargo and of rustup that a build reads also in each folder
/// above the workspace, from the root of the repository down.
const ABOVE: [&str; 4] = [
    ".cargo/config.toml",
    ".cargo/config",
    "rust-toolchain.toml",
    "rust-toolchain",
];

/// The parts of a `.cargo/config.toml` that put a crate of a folder in
/// place of another.
#[derive(Debug, Default, Deserialize)]
struct Config {
    /// `[patch.<registry>]`.
    #[serde(default)]
    patch: BTreeMap<String, BTreeMap<String, Dependency>>,
    /// `paths`: folders whose crates replace those of the same name.
    #[serde(default)]
    paths: Vec<String>,
}

/// A crate of a folder that `[patch]`, `[replace]`, or `paths` puts in
/// place of the crate `name`, or of any crate when `name` is `None`.
struct Patch {
    name: Option<String>,
    path: String,
    from: String,
}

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
        let patches = patches(sys, question, root, &manifests, &mut read)?;
        let above = above(sys, question, root);
        let lock = match &workspace.lockfile {
            Some(lockfile) => {
                let path = folder::join(root, lockfile);
                read.push(path.clone());
                read_text(sys, question, &path)?.and_then(|text| Lock::parse(&text))
            }
            None => None,
        };
        for crate_folder in crates {
            let Some(manifest) = manifests.get(*crate_folder) else {
                answer.projects.push(FoundProject {
                    path: (*crate_folder).to_owned(),
                    workspace: root.clone(),
                    needs: Vec::new(),
                    locked: None,
                    failure: failures.get(*crate_folder).cloned(),
                });
                continue;
            };
            let mut needs = links(crate_folder, manifest, &manifests, root);
            let reached = lock.as_ref().and_then(|lock| local(lock, manifest));
            for patch in &patches {
                let used = match (&reached, &patch.name) {
                    (Some(reached), Some(name)) => reached.contains(name),
                    _ => !reaches(&patch.path, crate_folder, &manifests, root),
                };
                if used && patch.path != **crate_folder {
                    needs.push(FoundLink {
                        path: patch.path.clone(),
                        from: patch.from.clone(),
                        only_tests: false,
                    });
                }
            }
            needs.extend(above.iter().cloned());
            needs.sort_by(|left, right| left.path.cmp(&right.path));
            needs.dedup_by(|left, right| left.path == right.path);
            answer.projects.push(FoundProject {
                path: (*crate_folder).to_owned(),
                workspace: root.clone(),
                needs,
                locked: lock.as_ref().and_then(|lock| locked(lock, manifest)),
                failure: None,
            });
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
        let mut globs = from_root(&table.members)?;
        globs.extend(from_root(&table.default_members)?);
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
    path_kinds(crate_folder, manifest, manifests, root)
        .into_keys()
        .collect()
}

/// [`path_dependencies`], each with whether only `[dev-dependencies]` name
/// it.
fn path_kinds(
    crate_folder: &str,
    manifest: &Manifest,
    manifests: &BTreeMap<String, Manifest>,
    root: &str,
) -> BTreeMap<String, bool> {
    let inherited = manifests
        .get(root)
        .and_then(|root_manifest| root_manifest.workspace.as_ref());
    let mut kinds: BTreeMap<String, bool> = BTreeMap::new();
    for (name, dependency, only_tests) in manifest.kinds() {
        let path = if dependency.inherited() {
            inherited
                .and_then(|table| table.dependencies.get(name))
                .and_then(Dependency::path)
                .and_then(|path| folder::resolve(root, path))
        } else {
            dependency
                .path()
                .and_then(|path| folder::resolve(crate_folder, path))
        };
        if let Some(path) = path {
            *kinds.entry(path).or_insert(only_tests) &= only_tests;
        }
    }
    kinds
}

/// The links of the crate in `crate_folder`: each folder that a dependency
/// of any kind names by `path`, and each file outside its folder that its
/// manifest names, such as a build script or the root file of a target. A
/// folder that is no crate, such as one that `ignore` hides, stays a link,
/// so the crate still reads its files.
fn links(
    crate_folder: &str,
    manifest: &Manifest,
    manifests: &BTreeMap<String, Manifest>,
    root: &str,
) -> Vec<FoundLink> {
    let from = folder::join(crate_folder, MANIFEST);
    let shared = manifests
        .get(root)
        .and_then(|root_manifest| root_manifest.workspace.as_ref())
        .map(|workspace| &workspace.package);
    let mut targets = path_kinds(crate_folder, manifest, manifests, root);
    let mut files: Vec<Option<String>> = manifest
        .target_paths()
        .map(|path| folder::resolve(crate_folder, path))
        .collect();
    if let Some(package) = &manifest.package {
        let named =
            |own: Option<&FileOrSwitch>, inherited: Option<&FileOrSwitch>, default| match own? {
                FileOrSwitch::File(path) => folder::resolve(crate_folder, path),
                FileOrSwitch::Switch(true) => folder::resolve(crate_folder, default),
                FileOrSwitch::Inherited { workspace: true } => match inherited? {
                    FileOrSwitch::File(path) => folder::resolve(root, path),
                    _ => None,
                },
                FileOrSwitch::Inherited { workspace: false } | FileOrSwitch::Switch(false) => None,
            };
        files.push(named(package.build.as_ref(), None, "build.rs"));
        files.push(named(
            package.readme.as_ref(),
            shared.and_then(|shared| shared.readme.as_ref()),
            "README.md",
        ));
        files.push(named(
            package.license_file.as_ref(),
            shared.and_then(|shared| shared.license_file.as_ref()),
            "LICENSE",
        ));
    }
    for file in files
        .into_iter()
        .flatten()
        .filter(|path| !folder::inside(path, crate_folder))
    {
        targets.insert(file, false);
    }
    targets
        .into_iter()
        .filter(|(target, _)| target != crate_folder)
        .map(|(path, only_tests)| FoundLink {
            path,
            from: from.clone(),
            only_tests,
        })
        .collect()
}

/// Each crate of a folder that the workspace in `root` puts in place of
/// another: `[patch]` and `[replace]` of its manifest, and `[patch]` and
/// `paths` of each `.cargo/config.toml` from its folder up to the root of
/// the repository.
fn patches(
    sys: &dyn Sys,
    question: &FindQuestion,
    root: &str,
    manifests: &BTreeMap<String, Manifest>,
    read: &mut Vec<String>,
) -> Result<Vec<Patch>, ExtensionError> {
    let mut patches = Vec::new();
    let from = folder::join(root, MANIFEST);
    if let Some(manifest) = manifests.get(root) {
        for (name, dependency) in manifest.patches() {
            if let Some(path) = dependency
                .path()
                .and_then(|path| folder::resolve(root, path))
            {
                patches.push(Patch {
                    name: Some(name.to_owned()),
                    path,
                    from: from.clone(),
                });
            }
        }
    }
    for base in folders_up(root) {
        for name in [".cargo/config.toml", ".cargo/config"] {
            let path = folder::join(&base, name);
            let Some(text) = read_text(sys, question, &path)? else {
                continue;
            };
            read.push(path.clone());
            let config: Config = toml_edit::de::from_str(&text).map_err(|error| {
                ExtensionError::new(format!(
                    "{path} cannot be read: {error}\n  fix: correct {path}"
                ))
            })?;
            for (key, dependency) in config.patch.values().flatten() {
                if let Some(target) = dependency
                    .path()
                    .and_then(|target| folder::resolve(&base, target))
                {
                    patches.push(Patch {
                        name: Some(dependency.crate_name(key).to_owned()),
                        path: target,
                        from: path.clone(),
                    });
                }
            }
            for target in config
                .paths
                .iter()
                .filter_map(|target| folder::resolve(&base, target))
            {
                let name = manifests
                    .get(&target)
                    .and_then(|manifest| manifest.package.as_ref())
                    .map(|package| package.name.clone());
                patches.push(Patch {
                    name,
                    path: target,
                    from: path.clone(),
                });
            }
        }
    }
    Ok(patches)
}

/// The files of [`ABOVE`] in each folder above `root`, as links to files that
/// are no project.
fn above(sys: &dyn Sys, question: &FindQuestion, root: &str) -> Vec<FoundLink> {
    folders_up(root)
        .into_iter()
        .filter(|base| base != root)
        .flat_map(|base| {
            Workspace::present(sys, &question.root, &base, &ABOVE)
                .into_iter()
                .map(move |name| folder::join(&base, &name))
        })
        .map(|path| FoundLink {
            from: path.clone(),
            path,
            only_tests: false,
        })
        .collect()
}

/// `folder` and each folder above it, up to the root of the repository.
fn folders_up(folder: &str) -> Vec<String> {
    let mut all = vec![folder.to_owned()];
    let mut current = folder.to_owned();
    while current != "." {
        current = current
            .rsplit_once('/')
            .map_or_else(|| ".".to_owned(), |(parent, _)| parent.to_owned());
        all.push(current.clone());
    }
    all
}

/// Whether the crate in `from` reaches the folder `to` through the `path`
/// dependencies of the crates of the repository.
fn reaches(from: &str, to: &str, manifests: &BTreeMap<String, Manifest>, root: &str) -> bool {
    let mut seen = BTreeSet::from([from.to_owned()]);
    let mut queue = vec![from.to_owned()];
    while let Some(current) = queue.pop() {
        let Some(manifest) = manifests.get(&current) else {
            continue;
        };
        for next in path_dependencies(&current, manifest, manifests, root) {
            if next == to {
                return true;
            }
            if seen.insert(next.clone()) {
                queue.push(next);
            }
        }
    }
    false
}

/// The crates of the repository that the crate of `manifest` reaches in
/// `lock`, by name.
fn local(lock: &Lock, manifest: &Manifest) -> Option<BTreeSet<String>> {
    let (name, version) = spec(manifest)?;
    lock.local(name, version)
}

/// What stands for the locked crates of the crate of `manifest`.
fn locked(lock: &Lock, manifest: &Manifest) -> Option<String> {
    let (name, version) = spec(manifest)?;
    lock.locked(name, version)
}

/// The name of the crate of `manifest`, and its version when it writes one.
fn spec(manifest: &Manifest) -> Option<(&str, Option<&str>)> {
    let package = manifest.package.as_ref()?;
    let version = match &package.version {
        Some(Inheritable::Value(version)) => Some(version.as_str()),
        Some(Inheritable::Inherited(_)) | None => None,
    };
    Some((&package.name, version))
}

/// The workspace in the folder `root`, with the root files that it has. A
/// workspace of more than one crate holds the manifest of each other member
/// as a stub.
fn workspace(sys: &dyn Sys, question: &FindQuestion, root: &str, shared: bool) -> Workspace {
    let files = Workspace::present(sys, &question.root, root, &ROOT_FILES);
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
