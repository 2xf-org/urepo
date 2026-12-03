//! `urepo config init`: detecting extensions, and writing the root file, `.urepo` and the
//! files another part of urepo asks for, with the view of what it found and wrote.

use std::path::{Path, PathBuf};

use futures::future;
use serde::Serialize;
use urepo_sys::Sys;

use crate::actions;
use crate::config::{ConfigError, Configuration};
use crate::error::Error;
use crate::error::Exits;
use crate::extension::{DiscoverRequest, MessageVersion};
use crate::init::config_init_request::ConfigInitRequest;
use crate::init::init_error::InitError;
use crate::model::{DryRun, relative_path};
use crate::model::{ExtensionName, Version, WorkspaceName};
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
    /// What each extension found, in the order asked.
    pub detected: Vec<DetectedExtension>,
    /// Each file and folder, written or left alone.
    pub entries: Vec<InitEntry>,
    /// What to set up in GitHub before the check workflow it writes can run.
    pub github_setup: Vec<String>,
}

/// What one extension found.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DetectedExtension {
    /// The extension's name.
    pub extension: String,
    /// The folders of the projects it found, relative to the workspace root.
    pub projects: Vec<String>,
    /// Whether the root file enables it: it found at least one project.
    pub enabled: bool,
}

/// A file or folder of `urepo config init`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InitEntry {
    /// The path relative to the workspace root.
    #[serde(serialize_with = "relative_path::serialize")]
    pub path: PathBuf,
    /// A file or a folder.
    pub kind: InitEntryKind,
    /// What happens to it.
    pub action: FileAction,
}

/// What an entry is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InitEntryKind {
    /// A file.
    File,
    /// A folder.
    Folder,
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

/// The folders `.urepo` holds that urepo creates.
const FOLDERS: [&str; 2] = [".urepo/extensions", ".urepo/releases"];

/// Relative path of the gitignore file that keeps machine state out of git.
const GITIGNORE_PATH: &str = ".urepo/.gitignore";

/// Contents written to `.urepo/.gitignore`.
const GITIGNORE_CONTENT: &str = "local/\n";

/// A file that `urepo config init` creates when absent.
struct PlannedFile<'a> {
    path: &'a Path,
    bytes: &'a [u8],
    executable: bool,
}

/// Detects the built-in extensions that find a project in the session's folder, and writes
/// the root file, `.urepo/extensions`, `.urepo/releases`, a
/// `.urepo/.gitignore` that ignores `local/`, and the files of
/// `request.files`. A file that exists is left alone. A check workflow it
/// writes that needs GitHub environments names them in `github_setup`. With
/// [`DryRun::On`] the view says the same and nothing is written.
///
/// # Errors
///
/// [`InitError::AlreadyWorkspace`] when the folder already has a root file,
/// [`InitError::InsideWorkspace`] when a folder above does,
/// [`InitError::ProjectFile`] when the folder has a project file,
/// [`InitError::Name`] when the folder's name is not a workspace name, an
/// extension's failure, and the world's refusal.
pub async fn workspace(
    session: &Session<'_>,
    request: &ConfigInitRequest<'_>,
) -> Result<ConfigInitView, Error> {
    let sys = session.sys();
    let folder = session.folder();
    let extensions = (session.catalog().built_in)(folder);
    check_free(sys, folder)?;
    let name = workspace_name(folder, request.name)?;

    let question = DiscoverRequest {
        v: MessageVersion,
        root: folder.display().to_string(),
    };
    let answers = future::join_all(
        extensions
            .iter()
            .map(|extension| extension.discover(sys, &question)),
    )
    .await;
    let mut detected = Vec::with_capacity(answers.len());
    let mut enabled: Vec<&ExtensionName> = Vec::new();
    for (extension, answer) in extensions.iter().zip(answers) {
        let projects: Vec<String> = answer?
            .map(|answer| {
                answer
                    .projects
                    .into_iter()
                    .map(|found| found.path)
                    .collect()
            })
            .unwrap_or_default();
        let found = !projects.is_empty();
        if found {
            enabled.push(extension.name());
        }
        detected.push(DetectedExtension {
            extension: extension.name().to_string(),
            projects,
            enabled: found,
        });
    }

    let root = root_file(&name, request.version, &enabled);
    let mut files = vec![
        PlannedFile {
            path: Path::new(Configuration::ROOT_FILE),
            bytes: root.as_bytes(),
            executable: false,
        },
        PlannedFile {
            path: Path::new(GITIGNORE_PATH),
            bytes: GITIGNORE_CONTENT.as_bytes(),
            executable: false,
        },
    ];
    files.extend(request.files.iter().map(|file| PlannedFile {
        path: file.path.as_path(),
        bytes: file.bytes.as_slice(),
        executable: file.executable,
    }));

    let mut github_setup = Vec::new();
    let mut entries = Vec::new();
    for relative in FOLDERS {
        let path = PathBuf::from(relative);
        let absent = absent(sys, &folder.join(&path))?;
        if absent && request.dry_run == DryRun::Off {
            sys.create_folder(&folder.join(&path))
                .map_err(|source| write_error(&path, source))?;
        }
        entries.push(InitEntry {
            path,
            kind: InitEntryKind::Folder,
            action: action(absent),
        });
    }
    for file in files {
        let full = folder.join(file.path);
        let absent = absent(sys, &full)?;
        if absent && file.path == Path::new(actions::CHECK_WORKFLOW_PATH) {
            github_setup = actions::github_setup(&String::from_utf8_lossy(file.bytes));
        }
        if absent && request.dry_run == DryRun::Off {
            sys.write_new(&full, file.bytes)
                .and_then(|_| sys.set_executable(&full, file.executable))
                .map_err(|source| write_error(file.path, source))?;
        }
        entries.push(InitEntry {
            path: file.path.to_path_buf(),
            kind: InitEntryKind::File,
            action: action(absent),
        });
    }
    Ok(ConfigInitView {
        v: 1,
        dry_run: request.dry_run,
        folder: folder.to_path_buf(),
        name: name.to_string(),
        detected,
        entries,
        github_setup,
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

/// Renders the initial `.urepo/urepo.toml` `[workspace]` table with a
/// header comment.
fn root_file(name: &WorkspaceName, version: &Version, extensions: &[&ExtensionName]) -> String {
    let list = extensions
        .iter()
        .map(|extension| format!("\"{extension}\""))
        .collect::<Vec<_>>()
        .join(", ");
    format!(
        "# the root file; marks the workspace and pins the version of urepo it uses\n\
         [workspace]\n\
         name       = \"{name}\"\n\
         urepo      = \"{version}\"\n\
         extensions = [{list}]\n\
         roots      = []\n"
    )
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
