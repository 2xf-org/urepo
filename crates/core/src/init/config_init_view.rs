//! `urepo config init`: writing the root file, `.urepo/.gitignore` and the files another part
//! of urepo asks for, with the view of what it wrote.

use std::path::{Path, PathBuf};

use serde::Serialize;
use urepo_sys::Sys;

use crate::config::{ConfigError, Configuration};
use crate::error::Error;
use crate::error::Exits;
use crate::init::config_init_request::ConfigInitRequest;
use crate::init::init_error::InitError;
use crate::model::{DryRun, StoreCredentials, Version, WorkspaceName, relative_path};
use crate::session::Session;

/// The view of `urepo config init`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ConfigInitView {
    /// The version of this view, 1.
    pub v: u32,
    /// Whether the files were written, or only decided.
    pub dry_run: DryRun,
    /// The workspace root.
    pub folder: PathBuf,
    /// The workspace's name.
    pub name: String,
    /// Each file, written or left alone.
    pub entries: Vec<InitEntry>,
    /// What to do before the files an extension generated work, when the
    /// command writes the first of them.
    pub setup: Vec<String>,
}

/// A file of `urepo config init`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InitEntry {
    /// The path relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub path: PathBuf,
    /// What happens to it.
    pub action: FileAction,
}

/// What `urepo config init` does with an entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum FileAction {
    /// The entry is new: written, or in a dry run, to be written.
    Create,
    /// The entry exists and is left as it is.
    LeaveAlone,
}

impl Exits for ConfigInitView {}

/// Relative path of the gitignore file that keeps machine state out of git.
const GITIGNORE_PATH: &str = ".urepo/.gitignore";

/// Contents written to `.urepo/.gitignore`.
const GITIGNORE_CONTENT: &str = "local/\n";

/// A file that `urepo config init` creates when absent.
struct PlannedFile<'a> {
    path: &'a Path,
    bytes: &'a [u8],
}

/// Writes the root file, a `.urepo/.gitignore` that ignores `local/`, and the files of
/// `request.files`. A file that exists is left alone. When it writes the
/// first of `request.files`, the view repeats `request.setup`. With
/// [`DryRun::On`] the view says the same and nothing is written.
///
/// # Errors
///
/// [`InitError::AlreadyWorkspace`] when the folder already has a root file,
/// [`InitError::InsideWorkspace`] when a folder above does,
/// [`InitError::ProjectFile`] when the folder has a project file,
/// [`InitError::Name`] when the folder's name is not a workspace name, and
/// the world's refusal.
pub async fn workspace(
    session: &Session<'_>,
    request: &ConfigInitRequest<'_>,
) -> Result<ConfigInitView, Error> {
    let sys = session.sys();
    let folder = session.folder();
    check_free(sys, folder)?;
    let name = workspace_name(folder, request.name)?;

    let root = root_file(&name, request.version, request.credentials);
    let mut files = vec![
        PlannedFile {
            path: Path::new(Configuration::ROOT_FILE),
            bytes: root.as_bytes(),
        },
        PlannedFile {
            path: Path::new(GITIGNORE_PATH),
            bytes: GITIGNORE_CONTENT.as_bytes(),
        },
    ];
    files.extend(request.files.iter().map(|file| PlannedFile {
        path: file.path.as_path(),
        bytes: file.bytes.as_slice(),
    }));

    let first = request.files.first().map(|file| file.path.as_path());
    let mut setup = Vec::new();
    let mut entries = Vec::new();
    for file in files {
        let full = folder.join(file.path);
        let absent = absent(sys, &full)?;
        if absent && Some(file.path) == first {
            setup = request.setup.to_vec();
        }
        if absent && request.dry_run == DryRun::Off {
            sys.write_new(&full, file.bytes)
                .map_err(|source| write_error(file.path, source))?;
        }
        entries.push(InitEntry {
            path: file.path.to_path_buf(),
            action: action(absent),
        });
    }
    Ok(ConfigInitView {
        v: 1,
        dry_run: request.dry_run,
        folder: folder.to_path_buf(),
        name: name.to_string(),
        entries,
        setup,
    })
}

/// Refuses a folder that holds a workspace, is inside one, or holds a
/// project file.
fn check_free(sys: &dyn Sys, folder: &Path) -> Result<(), Error> {
    match Configuration::find_workspace(sys, folder) {
        Ok(root) if root == folder => {
            return Err(InitError::AlreadyWorkspace {
                folder: folder.to_path_buf(),
            }
            .into());
        }
        Ok(root) => {
            return Err(InitError::InsideWorkspace {
                folder: folder.to_path_buf(),
                root,
            }
            .into());
        }
        Err(ConfigError::NoWorkspace { .. }) => {}
        Err(error) => return Err(error.into()),
    }
    let path = folder.join(Configuration::FILE_NAME);
    if exists(sys, &path)? {
        return Err(InitError::ProjectFile { path }.into());
    }
    Ok(())
}

/// The name `name` states, or the folder's own.
fn workspace_name(folder: &Path, name: Option<&str>) -> Result<WorkspaceName, InitError> {
    let text = name
        .map(str::to_owned)
        .or_else(|| {
            folder
                .file_name()
                .map(|name| name.to_string_lossy().into_owned())
        })
        .unwrap_or_default();
    text.parse()
        .map_err(|error: crate::model::NameError| InitError::Name {
            name: text,
            reason: error.reason,
        })
}

/// Renders the initial `.urepo/urepo.toml`: a header comment, the
/// `[workspace]` table, and `[store] credentials` when it is not the default.
fn root_file(name: &WorkspaceName, version: &Version, credentials: StoreCredentials) -> String {
    let mut text = format!(
        "# the root file; marks the workspace and pins the version of urepo it uses\n\
         [workspace]\n\
         name  = \"{name}\"\n\
         urepo = \"{version}\"\n\
         roots = []\n"
    );
    if credentials != StoreCredentials::default() {
        text.push_str(&format!(
            "\n[store]\ncredentials = \"{}\"\n",
            credentials.as_str()
        ));
    }
    text
}

/// Whether anything is at `path`.
fn exists(sys: &dyn Sys, path: &Path) -> Result<bool, InitError> {
    sys.metadata(path)
        .map(|found| found.is_some())
        .map_err(|source| write_error(path, source))
}

/// Whether nothing is at `path`.
fn absent(sys: &dyn Sys, path: &Path) -> Result<bool, InitError> {
    exists(sys, path).map(|found| !found)
}

/// The action for an entry that is absent or present.
fn action(absent: bool) -> FileAction {
    if absent {
        FileAction::Create
    } else {
        FileAction::LeaveAlone
    }
}

/// A refusal of the world about `path`.
fn write_error(path: &Path, source: urepo_sys::Error) -> InitError {
    InitError::Write {
        path: path.to_path_buf(),
        source,
    }
}
