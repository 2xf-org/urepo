//! Finding a workspace and loading its configuration through [`Sys`].

use std::collections::BTreeMap;
use std::path::{Component, Path, PathBuf};

use toml_edit::{Document, Item};
use urepo_sys::{Kind, Sys};

use crate::config::config_error::ConfigError;
use crate::config::cross_check;
use crate::config::files::extension_file::ExtensionFile;
use crate::config::files::lock_file::LockFile;
use crate::config::files::project_file::ProjectFile;
use crate::config::files::release_file::ReleaseFile;
use crate::config::files::root_file::RootFile;
use crate::config::files::tool_file::ToolFile;
use crate::config::problem::{FileCheck, FileProblems, Problem, ProblemKind, ProblemView};
use crate::error::Error;
use crate::model::{
    EnvironmentName, ExtensionName, ProjectName, StoreSettings, ToolName, Workspace, relative_path,
};

/// The name of every project file.
const FILE_NAME: &str = "urepo.toml";

/// The root file, relative to the workspace root.
const ROOT_FILE: &str = ".urepo/urepo.toml";

/// Every file of a workspace but the project files below its root, each read and
/// checked against the others.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Configuration {
    /// The absolute workspace root, the folder that holds `.urepo/`.
    pub folder: PathBuf,
    /// The root file.
    pub root: RootFile,
    /// The lock file, empty when the workspace has none or it has problems.
    pub lock: LockFile,
    /// Every release file, sorted by environment and project.
    pub releases: Vec<ReleaseFile>,
    /// Every local extension, sorted by name.
    pub extensions: Vec<ExtensionFile>,
    /// Every local tool, sorted by name.
    pub tools: Vec<ToolFile>,
}

impl Configuration {
    /// The name of every project file.
    pub const FILE_NAME: &'static str = FILE_NAME;

    /// The root file, relative to the workspace root.
    pub const ROOT_FILE: &'static str = ROOT_FILE;

    /// The nearest folder from `start` upward whose `.urepo/urepo.toml`
    /// holds a `[workspace]` table.
    ///
    /// # Errors
    ///
    /// [`ConfigError::NoWorkspace`] when there is none,
    /// [`ConfigError::OldLayout`] when a folder on the way holds an
    /// `urepo.toml` with a `[workspace]` table, or the root holds any
    /// `urepo.toml`, [`ConfigError::Problems`] when a file on the way is not
    /// TOML, and [`ConfigError::Read`] when one cannot be read.
    pub fn find_workspace(sys: &dyn Sys, start: &Path) -> Result<PathBuf, ConfigError> {
        // `.urepo` is never a root, and its own `urepo.toml` is the root
        // file of the folder above.
        let folders = start
            .ancestors()
            .filter(|folder| folder.file_name().is_none_or(|name| name != ".urepo"));
        for folder in folders {
            let old = folder.join(FILE_NAME);
            let old_source = read_text(sys, &old)?;
            let root = folder.join(ROOT_FILE);
            if let Some(source) = read_text(sys, &root)?
                && names_workspace(&parse_root(&root, &source)?)
            {
                if old_source.is_some() {
                    return Err(ConfigError::OldLayout { path: old });
                }
                return Ok(folder.to_path_buf());
            }
            if let Some(source) = old_source
                && names_workspace(&parse_root(&old, &source)?)
            {
                return Err(ConfigError::OldLayout { path: old });
            }
        }
        Err(ConfigError::NoWorkspace {
            start: start.to_path_buf(),
        })
    }

    /// The file that holds the tables of the project in `folder`, both
    /// relative to the workspace root: the root file for the root folder
    /// (`""` or `.`), and the folder's `urepo.toml` for any other.
    #[must_use]
    pub fn project_file_path(folder: &Path) -> PathBuf {
        if is_root(folder) {
            PathBuf::from(ROOT_FILE)
        } else {
            PathBuf::from(relative_path::join(
                &relative_path::slashed(folder),
                FILE_NAME,
            ))
        }
    }

    /// Whether `folder` holds a `.urepo/urepo.toml` with a `[workspace]`
    /// table, which makes it the root of a workspace of its own. The
    /// walks of an outer workspace never enter such a folder: nothing below
    /// it is a project of the outer one or in any of its projects' trees. A
    /// file that cannot be read or is not TOML holds none, and is left to
    /// the checks of the workspace it belongs to.
    #[must_use]
    pub fn holds_workspace(sys: &dyn Sys, folder: &Path) -> bool {
        let Ok(Some(source)) = read_text(sys, &folder.join(ROOT_FILE)) else {
            return false;
        };
        Document::parse(source.as_str()).is_ok_and(|document| names_workspace(&document))
    }

    /// Finds the workspace from `start`, and reads its root file, its lock
    /// file, its release files and its local extensions. `builtins` are the
    /// names of the extensions compiled into `urepo`, which a local extension
    /// may not take.
    ///
    /// The root file and the lock file live in `.urepo/` at the workspace
    /// root. A path written in the root file is relative to the workspace
    /// root, not to `.urepo/`: the one exception to the rule that a path is
    /// relative to the file that states it, since the root file holds the
    /// root project's tables and the workspace's `roots`.
    ///
    /// # Errors
    ///
    /// Every problem of every file in one [`ConfigError::Problems`], or why
    /// the workspace or a file cannot be read.
    pub fn load(sys: &dyn Sys, start: &Path, builtins: &[ExtensionName]) -> Result<Self, Error> {
        let loaded = load(sys, start, builtins)?;
        let files: Vec<FileProblems> = loaded
            .problems
            .into_iter()
            .filter(|(_, problems)| !problems.is_empty())
            .map(|(path, problems)| FileProblems { path, problems })
            .collect();
        match loaded.configuration {
            Some(configuration) if files.is_empty() => Ok(configuration),
            _ => Err(ConfigError::Problems { files }.into()),
        }
    }

    /// The file checks of `urepo config check`: every file [`Configuration::load`]
    /// reads, each with its problems, which may be none, and the
    /// configuration itself when the root file reads, so that later checks
    /// need not read the files again. It is `Some` even when other files have
    /// problems.
    ///
    /// # Errors
    ///
    /// When there is no workspace, or a file cannot be read.
    pub fn check_and_load(
        sys: &dyn Sys,
        start: &Path,
        builtins: &[ExtensionName],
    ) -> Result<(Vec<FileCheck>, Option<Self>), ConfigError> {
        let loaded = load(sys, start, builtins)?;
        let files = loaded
            .problems
            .into_iter()
            .map(|(path, problems)| FileCheck {
                path,
                problems: problems.into_iter().map(ProblemView::from).collect(),
            })
            .collect();
        Ok((files, loaded.configuration))
    }

    /// Reads the project file in `folder`, relative to the workspace root,
    /// and checks it against the root file, or `None` when the folder has no
    /// `urepo.toml`. For the root folder (`""` or `.`), it is the root
    /// file's project tables, already read and checked, or `None` when the
    /// root file has none.
    ///
    /// # Errors
    ///
    /// The file's problems in one [`ConfigError::Problems`], or why it cannot
    /// be read.
    pub fn load_project(
        &self,
        sys: &dyn Sys,
        folder: &Path,
    ) -> Result<Option<ProjectFile>, ConfigError> {
        if is_root(folder) {
            return Ok(self.root.project.clone());
        }
        let path = Self::project_file_path(folder);
        let Some(source) = read_text(sys, &self.folder.join(&path))? else {
            return Ok(None);
        };
        self.check_project(&source)
            .map(Some)
            .map_err(|problems| ConfigError::single_file(path, problems))
    }

    /// Reads the text of a project file and checks it against the root file.
    ///
    /// # Errors
    ///
    /// Every problem of the file.
    pub fn check_project(&self, source: &str) -> Result<ProjectFile, Vec<Problem>> {
        let file = ProjectFile::parse(source)?;
        let problems = cross_check::project_file(&self.root, &file);
        if problems.is_empty() {
            Ok(file)
        } else {
            Err(problems)
        }
    }

    /// Reads `.urepo/urepo.lock` of the workspace at `folder` again, as
    /// [`Configuration::load`] reads it, for a writer that changes it: empty
    /// when the workspace has none.
    ///
    /// # Errors
    ///
    /// The file's problems in one [`ConfigError::Problems`], or why it cannot
    /// be read.
    pub(crate) fn read_lock(sys: &dyn Sys, folder: &Path) -> Result<LockFile, ConfigError> {
        let Some(source) = read_text(sys, &folder.join(LockFile::PATH))? else {
            return Ok(LockFile::default());
        };
        LockFile::parse(&source)
            .map_err(|problems| ConfigError::single_file(PathBuf::from(LockFile::PATH), problems))
    }

    /// The workspace with configuration defaults applied and environments in
    /// chain order.
    #[must_use]
    pub fn workspace(&self) -> Workspace {
        let root = &self.root;
        Workspace {
            name: root.workspace.name.clone(),
            folder: self.folder.clone(),
            urepo: root.workspace.urepo.clone(),
            extensions: root.workspace.extensions.clone().unwrap_or_default(),
            roots: root.workspace.roots.clone().unwrap_or_default(),
            tools: root.tools.clone(),
            variables: root.variables.clone(),
            store: StoreSettings {
                remote: root.store.remote.clone(),
                images: root.store.images.clone(),
                keep: root.store.keep.unwrap_or(StoreSettings::DEFAULT_KEEP),
            },
            environments: root
                .chain()
                .into_iter()
                .map(|table| table.to_environment())
                .collect(),
            contracts: root
                .contracts
                .iter()
                .map(|table| (table.name.clone(), table.to_contract()))
                .collect(),
        }
    }
}

/// What loading found: the configuration when every file read on its own,
/// and the problems of every file read, keyed by its path relative to the
/// workspace root.
struct Loaded {
    configuration: Option<Configuration>,
    problems: BTreeMap<PathBuf, Vec<Problem>>,
}

/// Reads every file of the workspace found from `start` and checks each
/// against the others, keeping every problem.
fn load(sys: &dyn Sys, start: &Path, builtins: &[ExtensionName]) -> Result<Loaded, ConfigError> {
    let folder = Configuration::find_workspace(sys, start)?;
    let mut problems: BTreeMap<PathBuf, Vec<Problem>> = BTreeMap::new();
    let mut record =
        |path: PathBuf, found: Vec<Problem>| problems.entry(path).or_default().extend(found);

    let root_source = read_text(sys, &folder.join(ROOT_FILE))?.unwrap_or_default();
    let root = RootFile::parse(&root_source);
    record(
        PathBuf::from(ROOT_FILE),
        root.as_ref().err().cloned().unwrap_or_default(),
    );

    let lock = match read_text(sys, &folder.join(LockFile::PATH))? {
        Some(source) => {
            let lock = LockFile::parse(&source);
            record(
                PathBuf::from(LockFile::PATH),
                lock.as_ref().err().cloned().unwrap_or_default(),
            );
            lock.unwrap_or_default()
        }
        None => LockFile::default(),
    };

    let mut extensions = Vec::new();
    for (path, stem) in extension_paths(sys, &folder, &mut record)? {
        let source = read_text(sys, &folder.join(&path))?.unwrap_or_default();
        match ExtensionFile::parse(&source) {
            Ok(file) => {
                record(path, cross_check::extension_file(&file, &stem, builtins));
                extensions.push(file);
            }
            Err(found) => record(path, found),
        }
    }
    extensions.sort_by(|left, right| left.name.cmp(&right.name));

    let mut tools = Vec::new();
    for (path, name) in tool_paths(sys, &folder, &mut record)? {
        let source = read_text(sys, &folder.join(&path))?.unwrap_or_default();
        match ToolFile::parse(&source, name) {
            Ok(file) => {
                record(path, Vec::new());
                tools.push(file);
            }
            Err(found) => record(path, found),
        }
    }

    let mut releases = Vec::new();
    for (path, environment, project) in release_paths(sys, &folder, &mut record)? {
        let source = read_text(sys, &folder.join(&path))?.unwrap_or_default();
        match ReleaseFile::parse(&source, environment, project) {
            Ok(file) => {
                let found = root
                    .as_ref()
                    .map(|root| cross_check::release_file(root, &file));
                record(path, found.unwrap_or_default());
                releases.push(file);
            }
            Err(found) => record(path, found),
        }
    }
    releases.sort_by(|left, right| {
        (&left.environment, &left.project).cmp(&(&right.environment, &right.project))
    });

    let configuration = root.ok().map(|root| {
        record(
            PathBuf::from(ROOT_FILE),
            cross_check::enabled_extensions(&root, &extensions, builtins),
        );
        if let Some(project) = &root.project {
            record(
                PathBuf::from(ROOT_FILE),
                cross_check::project_file(&root, project),
            );
        }
        Configuration {
            folder,
            root,
            lock,
            releases,
            extensions,
            tools,
        }
    });
    Ok(Loaded {
        configuration,
        problems,
    })
}

/// Every file in `.urepo/extensions`, with its name without `.toml`.
/// Anything else in the folder is a problem, except names that start with `.`.
fn extension_paths(
    sys: &dyn Sys,
    folder: &Path,
    record: &mut impl FnMut(PathBuf, Vec<Problem>),
) -> Result<Vec<(PathBuf, String)>, ConfigError> {
    let mut paths = Vec::new();
    for entry in list(sys, &folder.join(ExtensionFile::FOLDER))? {
        let path = PathBuf::from(relative_path::join(ExtensionFile::FOLDER, &entry.name));
        match entry.name.strip_suffix(".toml") {
            Some(stem) if entry.kind != Kind::Folder => paths.push((path, stem.to_owned())),
            _ => record(path, vec![stray("an extension file named `<name>.toml`")]),
        }
    }
    Ok(paths)
}

/// Every file in `.urepo/tools`, with the tool its name names. Anything else
/// in the folder is a problem, except names that start with `.`.
fn tool_paths(
    sys: &dyn Sys,
    folder: &Path,
    record: &mut impl FnMut(PathBuf, Vec<Problem>),
) -> Result<Vec<(PathBuf, ToolName)>, ConfigError> {
    let mut paths = Vec::new();
    for entry in list(sys, &folder.join(ToolFile::FOLDER))? {
        let path = PathBuf::from(relative_path::join(ToolFile::FOLDER, &entry.name));
        let name = entry
            .name
            .strip_suffix(".toml")
            .and_then(|stem| stem.parse::<ToolName>().ok())
            .filter(|name| name.as_str() != "rust");
        match name {
            Some(name) if entry.kind != Kind::Folder => paths.push((path, name)),
            _ => record(
                path,
                vec![stray("a tool file named `<tool>.toml`, not `rust`")],
            ),
        }
    }
    Ok(paths)
}

/// Every release file under `.urepo/releases`, with its environment and
/// project. A folder there is an environment, and the path of a file below
/// it, without `.toml`, is a project name.
fn release_paths(
    sys: &dyn Sys,
    folder: &Path,
    record: &mut impl FnMut(PathBuf, Vec<Problem>),
) -> Result<Vec<(PathBuf, EnvironmentName, ProjectName)>, ConfigError> {
    let mut paths = Vec::new();
    for entry in list(sys, &folder.join(ReleaseFile::FOLDER))? {
        let path = relative_path::join(ReleaseFile::FOLDER, &entry.name);
        let environment = match (entry.kind, entry.name.parse::<EnvironmentName>()) {
            (Kind::Folder, Ok(environment)) => environment,
            _ => {
                record(
                    PathBuf::from(path),
                    vec![stray("a folder named for an environment")],
                );
                continue;
            }
        };
        let mut pending: Vec<(String, String)> = vec![(path, String::new())];
        while let Some((below, prefix)) = pending.pop() {
            for child in list(sys, &folder.join(&below))? {
                let path = relative_path::join(&below, &child.name);
                let name = format!("{prefix}{}", child.name);
                if child.kind == Kind::Folder {
                    pending.push((path, format!("{name}/")));
                    continue;
                }
                match name.strip_suffix(".toml").map(str::parse::<ProjectName>) {
                    Some(Ok(project)) => {
                        paths.push((PathBuf::from(path), environment.clone(), project));
                    }
                    _ => record(
                        PathBuf::from(path),
                        vec![stray("a release file named `<project>.toml`")],
                    ),
                }
            }
        }
    }
    paths.sort();
    Ok(paths)
}

/// The problem of a file that does not belong where it is.
fn stray(belongs: &str) -> Problem {
    Problem::new(
        None,
        ProblemKind::Misplaced {
            belongs: belongs.to_owned(),
        },
    )
}

/// The entries of `folder` whose names do not start with `.`, or none when
/// it does not exist.
fn list(sys: &dyn Sys, folder: &Path) -> Result<Vec<urepo_sys::Entry>, ConfigError> {
    match sys.list(folder) {
        Ok(entries) => Ok(entries
            .into_iter()
            .filter(|entry| !entry.name.starts_with('.'))
            .collect()),
        Err(urepo_sys::Error::NotFound { .. }) => Ok(Vec::new()),
        Err(source) => Err(ConfigError::Read {
            path: folder.to_path_buf(),
            source,
        }),
    }
}

/// Whether the relative `folder` is the workspace root.
fn is_root(folder: &Path) -> bool {
    folder
        .components()
        .all(|component| component == Component::CurDir)
}

/// The file at `path` with text `source` as a TOML document, or its problems
/// when it is not TOML.
fn parse_root<'source>(
    path: &Path,
    source: &'source str,
) -> Result<Document<&'source str>, ConfigError> {
    Document::parse(source).map_err(|_| {
        let problems = RootFile::parse(source).err().unwrap_or_default();
        ConfigError::single_file(path.to_path_buf(), problems)
    })
}

/// Whether a parsed `urepo.toml` has a `[workspace]` table.
fn names_workspace(document: &Document<&str>) -> bool {
    document
        .as_table()
        .get("workspace")
        .is_some_and(Item::is_table_like)
}

/// The text of the file at `path`, or `None` when it does not exist.
fn read_text(sys: &dyn Sys, path: &Path) -> Result<Option<String>, ConfigError> {
    let bytes = match sys.read(path) {
        Ok(bytes) => bytes,
        Err(urepo_sys::Error::NotFound { .. }) => return Ok(None),
        Err(source) => {
            return Err(ConfigError::Read {
                path: path.to_path_buf(),
                source,
            });
        }
    };
    String::from_utf8(bytes).map(Some).map_err(|_| {
        ConfigError::single_file(
            path.to_path_buf(),
            vec![Problem::new(
                None,
                ProblemKind::Syntax {
                    reason: "the file is not UTF-8".to_owned(),
                },
            )],
        )
    })
}
