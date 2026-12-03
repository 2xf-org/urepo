//! Translating a `mise.toml` into the root file, project files and script
//! files, in place and without touching `mise.toml`.

use std::collections::BTreeMap;
use std::path::Path;

use toml_edit::{DocumentMut, Item};
use urepo_sys::{Kind, Sys};

use crate::edited_files::EditedFiles;
use crate::import_error::ImportError;
use crate::import_request::ImportRequest;
use crate::import_view::{
    ChangeAction, ChangedFile, IgnoredTable, ImportView, Outcome, RenamedTask, Summary,
    TaskOutcome, ToolOutcome, VariableOutcome,
};
use crate::mise_task::{self, Analysis, Context, RunPart};
use crate::mise_template;
use crate::urepo_tables;
use urepo_core::config::{
    ConfigError, Configuration, FileProblems, Problem, ProjectFile, RootFile, TaskTable,
};
use urepo_core::model::{
    DryRun, ProjectName, TaskAddress, TaskReference, ToolName, VariableName, Version, relative_path,
};
use urepo_core::session::Session;

/// The name of a mise file.
const MISE_FILE: &str = "mise.toml";

/// Folders where mise reads tasks that are script files.
const SCRIPT_FOLDERS: [&str; 4] = [
    "mise-tasks",
    ".mise/tasks",
    ".config/mise/tasks",
    "mise/tasks",
];

/// The tables of a `mise.toml` the import reads.
const READ_TABLES: [&str; 4] = ["tools", "env", "tasks", "vars"];

/// Translates every `mise.toml` of the workspace resolved by `session`
/// (the root's and every project folder's that holds one) against the
/// workspace's tool catalog.
///
/// # Errors
///
/// When the graph cannot load, a `mise.toml` is missing or unreadable, or the
/// resulting configuration would be invalid.
pub async fn mise_workspace(
    session: &Session<'_>,
    dry_run: DryRun,
) -> Result<ImportView, ImportError> {
    let graph = session.graph().await?;
    let root = &graph.workspace().folder;
    let projects: Vec<String> = graph
        .projects()
        .map(|project| relative_path::slashed(&project.folder))
        .filter(|folder| !folder.is_empty())
        .collect();
    let folders: Vec<String> = projects
        .iter()
        .filter(|folder| {
            matches!(
                session.sys().metadata(&root.join(folder).join(MISE_FILE)),
                Ok(Some(_))
            )
        })
        .cloned()
        .collect();
    let known_tools: Vec<ToolName> = session
        .tool_catalog()?
        .tools()
        .iter()
        .filter_map(|tool| tool.parse().ok())
        .collect();
    let request = ImportRequest {
        projects: &projects,
        folders: &folders,
        known_tools: &known_tools,
        dry_run,
    };
    mise(session, &request)
}

/// Translates the `mise.toml` of the workspace, and of each folder of
/// `request.folders`, into tools, variables and tasks of the root file and of
/// project files, editing them in place. Every tool, variable and task of
/// the `mise.toml` appears in the view with its outcome, and nothing is
/// translated that would mean something else in urepo. A key that exists
/// is left alone, so a second run changes nothing. See the module's table
/// for each rule.
///
/// # Errors
///
/// [`ImportError::NoMise`] when a file to import is missing,
/// [`ImportError::Invalid`] when a result would not load, which leaves
/// every file as it was, and the workspace's or the world's failure.
pub fn mise(session: &Session<'_>, request: &ImportRequest<'_>) -> Result<ImportView, ImportError> {
    let sys = session.sys();
    let root =
        Configuration::find_workspace(sys, session.folder()).map_err(urepo_core::Error::from)?;
    let mut files = EditedFiles::new(sys, &root);
    let (roots, root_project) = root_names(&mut files)?;

    let mut sources = vec![String::new()];
    for folder in request.folders {
        let folder = folder.trim_matches('/').to_owned();
        if !sources.contains(&folder) {
            sources.push(folder);
        }
    }

    let mut importer = Importer {
        sys,
        root: &root,
        request,
        roots,
        root_project,
        scripts: Vec::new(),
        missing_from_catalog: Vec::new(),
        files,
        view: ImportView {
            v: 1,
            dry_run: request.dry_run,
            tools: Vec::new(),
            variables: Vec::new(),
            tasks: Vec::new(),
            files: Vec::new(),
            ignored: Vec::new(),
            renames: Vec::new(),
            summary: Summary::default(),
        },
    };
    for source in &sources {
        importer.import(source)?;
    }
    importer.finish()
}

/// The `roots` of the root file, which a project's name is taken after, and
/// the name of the root project.
fn root_names(files: &mut EditedFiles<'_>) -> Result<(Vec<String>, ProjectName), ImportError> {
    let relative = Path::new(Configuration::ROOT_FILE);
    let text = files.edit(relative)?.to_string();
    match RootFile::parse(&text) {
        Ok(root) => {
            let named = root
                .project
                .and_then(|project| project.project)
                .and_then(|table| table.name);
            let name = named.unwrap_or_else(|| {
                root.workspace
                    .name
                    .as_str()
                    .parse()
                    .expect("a workspace name is a project name")
            });
            Ok((root.workspace.roots.unwrap_or_default(), name))
        }
        Err(problems) => {
            let files = vec![FileProblems {
                path: relative.to_path_buf(),
                problems,
            }];
            Err(urepo_core::Error::from(ConfigError::Problems { files }).into())
        }
    }
}

/// One import in progress.
struct Importer<'call> {
    sys: &'call dyn Sys,
    root: &'call Path,
    request: &'call ImportRequest<'call>,
    roots: Vec<String>,
    root_project: ProjectName,
    scripts: Vec<(String, String)>,
    missing_from_catalog: Vec<String>,
    files: EditedFiles<'call>,
    view: ImportView,
}

/// A task that can be written once its dependencies are known.
struct Candidate {
    analysis: Analysis,
    address: TaskAddress,
}

impl Importer<'_> {
    /// Imports the `mise.toml` of `source`, a folder relative to the root.
    fn import(&mut self, source: &str) -> Result<(), ImportError> {
        let mise_path = Path::new(source).join(MISE_FILE);
        let mise = self.files.read_existing(&mise_path)?;
        let destination = Configuration::project_file_path(Path::new(source));

        let variables = plain_variables(&mise);
        self.tools(&mise, &mise_path, &destination)?;
        self.variables(&mise, &mise_path, &destination, &variables, source)?;
        self.tasks(&mise, &mise_path, source, &variables)?;
        self.script_tasks(&mise_path, source);
        for (table, _) in mise.iter() {
            if !READ_TABLES.contains(&table) {
                self.view.ignored.push(IgnoredTable {
                    source: mise_path.clone(),
                    table: table.to_owned(),
                });
            }
        }
        Ok(())
    }

    fn tools(
        &mut self,
        mise: &DocumentMut,
        mise_path: &Path,
        destination: &Path,
    ) -> Result<(), ImportError> {
        let Some(tools) = mise.get("tools").and_then(Item::as_table_like) else {
            return Ok(());
        };
        for (key, item) in tools.iter() {
            let outcome = self.tool(key, item, destination)?;
            self.view.tools.push(ToolOutcome {
                source: mise_path.to_path_buf(),
                tool: key.to_owned(),
                outcome,
            });
        }
        Ok(())
    }

    fn tool(&mut self, key: &str, item: &Item, destination: &Path) -> Result<Outcome, ImportError> {
        if key == "rust" {
            return Ok(to_port(
                "urepo leaves Rust to rustup, and the cargo extension reads rust-toolchain.toml: pin the toolchain in rust-toolchain.toml",
            ));
        }
        let known = key
            .parse::<ToolName>()
            .is_ok_and(|name| self.request.known_tools.contains(&name));
        if !known {
            self.missing_from_catalog.push(key.to_owned());
            return Ok(to_port(format!(
                "`{key}` is not a tool of the catalog: install it another way, or add it to the catalog"
            )));
        }
        let Some(version) = item.as_str() else {
            return Ok(to_port("its version is not a plain string"));
        };
        if let Err(error) = version.parse::<Version>() {
            return Ok(to_port(format!(
                "`{version}` is not an exact version: {}",
                error.reason
            )));
        }
        let document = self.files.edit(destination)?;
        let key_path = format!("tools.{key}");
        if urepo_tables::contains(document, "tools", key) {
            return Ok(present(destination, key_path));
        }
        let comment = if destination == Path::new(Configuration::ROOT_FILE) {
            "the version of each tool every project uses"
        } else {
            "versions that replace the root's for this project only"
        };
        urepo_tables::insert_entry(document, "tools", comment, key, version);
        Ok(translated(destination, key_path))
    }

    fn variables(
        &mut self,
        mise: &DocumentMut,
        mise_path: &Path,
        destination: &Path,
        variables: &BTreeMap<String, String>,
        source: &str,
    ) -> Result<(), ImportError> {
        let Some(env) = mise.get("env").and_then(Item::as_table_like) else {
            return Ok(());
        };
        for (key, item) in env.iter() {
            let outcome = self.variable(key, item, destination, variables, source)?;
            self.view.variables.push(VariableOutcome {
                source: mise_path.to_path_buf(),
                variable: key.to_owned(),
                outcome,
            });
        }
        Ok(())
    }

    fn variable(
        &mut self,
        key: &str,
        item: &Item,
        destination: &Path,
        variables: &BTreeMap<String, String>,
        source: &str,
    ) -> Result<Outcome, ImportError> {
        if key == "_" {
            return Ok(to_port(
                "`_` holds directives of mise, such as `path`, which have no counterpart: put the folder on PATH in the commands that need it",
            ));
        }
        let Some(text) = item.as_str() else {
            return Ok(to_port("its value is not a plain string"));
        };
        let value = match mise_template::render(text, variables) {
            Ok(value) => value,
            Err(reason) => return Ok(to_port(reason)),
        };
        if source.is_empty() && is_relative_path(&value) {
            return Ok(to_port(format!(
                "`{value}` is a path relative to the workspace root, and a task of a project runs in the folder of its project: write the path relative to that folder in the task"
            )));
        }
        if key.parse::<VariableName>().is_err() {
            return Ok(to_port(format!("`{key}` is not a variable name")));
        }
        let document = self.files.edit(destination)?;
        let key_path = format!("env.{key}");
        if urepo_tables::contains(document, "env", key) {
            return Ok(present(destination, key_path));
        }
        let comment = if source.is_empty() {
            "variables given to every task"
        } else {
            "variables given to the tasks of this project"
        };
        urepo_tables::insert_entry(document, "env", comment, key, &value);
        Ok(translated(destination, key_path))
    }

    fn tasks(
        &mut self,
        mise: &DocumentMut,
        mise_path: &Path,
        source: &str,
        variables: &BTreeMap<String, String>,
    ) -> Result<(), ImportError> {
        let Some(tasks) = mise.get("tasks").and_then(Item::as_table_like) else {
            return Ok(());
        };
        let root = self.root;
        let sys = self.sys;
        let exists = |path: &str| matches!(sys.metadata(&root.join(path)), Ok(Some(_)));
        let context = Context {
            source,
            variables,
            projects: self.request.projects,
            exists: &exists,
        };

        let names: Vec<&str> = tasks.iter().map(|(name, _)| name).collect();
        let mut left: BTreeMap<String, String> = BTreeMap::new();
        let mut candidates: BTreeMap<String, Candidate> = BTreeMap::new();
        let mut claimed: BTreeMap<TaskAddress, String> = BTreeMap::new();
        for (name, item) in tasks.iter() {
            let analysis = match mise_task::analyse(name, item, &context) {
                Ok(analysis) => analysis,
                Err(reason) => {
                    left.insert(name.to_owned(), reason);
                    continue;
                }
            };
            let address = match self.address(&analysis) {
                Ok(address) => address,
                Err(reason) => {
                    left.insert(name.to_owned(), reason);
                    continue;
                }
            };
            if let Some(other) = claimed.get(&address) {
                left.insert(
                    name.to_owned(),
                    format!(
                        "`{address}` is already the task that `{other}` became: rename one of them"
                    ),
                );
                continue;
            }
            claimed.insert(address.clone(), name.to_owned());
            candidates.insert(name.to_owned(), Candidate { analysis, address });
        }

        loop {
            let broken: Vec<(String, String)> = candidates
                .iter()
                .filter_map(|(name, candidate)| {
                    let analysis = &candidate.analysis;
                    let reason = analysis
                        .dependencies
                        .iter()
                        .chain(&analysis.called)
                        .find_map(|dependency| {
                            if candidates.contains_key(dependency) {
                                None
                            } else if names.contains(&dependency.as_str()) {
                                Some(format!(
                                    "it needs `{dependency}`, which is to port by hand: port that first"
                                ))
                            } else {
                                Some(format!(
                                    "it needs `{dependency}`, which no task of mise.toml defines"
                                ))
                            }
                        })?;
                    Some((name.clone(), reason))
                })
                .collect();
            if broken.is_empty() {
                break;
            }
            for (name, reason) in broken {
                candidates.remove(&name);
                left.insert(name, reason);
            }
        }

        let mut outcomes: BTreeMap<String, TaskOutcome> = BTreeMap::new();
        for (name, reason) in &left {
            outcomes.insert(
                name.clone(),
                outcome(mise_path, name, None, to_port(reason)),
            );
        }
        let addresses: BTreeMap<&str, &TaskAddress> = candidates
            .iter()
            .map(|(name, candidate)| (name.as_str(), &candidate.address))
            .collect();
        for &name in &names {
            let Some(candidate) = candidates.get(name) else {
                continue;
            };
            let analysis = &candidate.analysis;
            let after: Vec<TaskReference> = analysis
                .dependencies
                .iter()
                .map(|dependency| {
                    let address = addresses[dependency.as_str()];
                    if address.project == candidate.address.project {
                        TaskReference::Local(address.task.clone())
                    } else {
                        TaskReference::Address(address.clone())
                    }
                })
                .collect();
            let run = analysis
                .run
                .iter()
                .map(|part| match part {
                    RunPart::Command(command) => command.clone(),
                    RunPart::Task(task) => format!("urepo task run {}", addresses[task.as_str()]),
                })
                .collect();
            let table = TaskTable {
                run,
                description: analysis.description.clone(),
                after: (!after.is_empty()).then_some(after),
                inputs: analysis.inputs.clone(),
                outputs: analysis.outputs.clone(),
                confirm: analysis.confirm.clone(),
                cache: analysis.cache,
                ..TaskTable::default()
            };
            let destination = Configuration::project_file_path(Path::new(&analysis.place.folder));
            let key = format!("task.{}", analysis.place.name);
            let taken = match &analysis.script {
                Some(script) => self.script_taken(&script.path),
                None => false,
            };
            let document = self.files.edit(&destination)?;
            let result = if urepo_tables::contains(document, "task", analysis.place.name.as_str()) {
                present(&destination, key)
            } else if taken {
                let path = analysis
                    .script
                    .as_ref()
                    .map_or("", |script| script.path.as_str());
                to_port(format!(
                    "its script would be written to `{path}`, which is already a file: move that file, or write the script by hand"
                ))
            } else {
                let comment = format!("from the mise task `{name}`");
                urepo_tables::insert_task(document, analysis.place.name.as_str(), &comment, &table);
                if let Some(script) = &analysis.script {
                    self.scripts
                        .push((script.path.clone(), script.content.clone()));
                }
                translated(&destination, key)
            };
            let translated_here = matches!(result, Outcome::Translated { .. });
            let mut done = outcome(
                mise_path,
                name,
                translated_here.then(|| candidate.address.to_string()),
                result,
            );
            if translated_here {
                done.notes.clone_from(&analysis.notes);
                if analysis.place.renamed {
                    self.view.renames.push(RenamedTask {
                        task: name.to_owned(),
                        address: candidate.address.to_string(),
                    });
                }
            }
            outcomes.insert(name.to_owned(), done);
        }
        for name in names {
            if let Some(done) = outcomes.remove(name) {
                self.view.tasks.push(done);
            }
        }
        Ok(())
    }

    /// Whether a file is already at `path`, or an earlier task of this
    /// import writes one there.
    fn script_taken(&self, path: &str) -> bool {
        self.scripts.iter().any(|(planned, _)| planned == path)
            || matches!(self.sys.metadata(&self.root.join(path)), Ok(Some(_)))
    }

    /// The address of the translated task, named after the project's folder.
    fn address(&self, analysis: &Analysis) -> Result<TaskAddress, String> {
        let project = if analysis.place.folder.is_empty() {
            self.root_project.clone()
        } else {
            ProjectName::from_folder(&analysis.place.folder, &self.roots).map_err(|error| {
                format!(
                    "`{}` is not a project name: {}",
                    analysis.place.folder, error.reason
                )
            })?
        };
        Ok(TaskAddress {
            project,
            task: analysis.place.name.clone(),
        })
    }

    /// Lists each script file mise reads as a task, which has no `run` to
    /// translate.
    fn script_tasks(&mut self, mise_path: &Path, source: &str) {
        let mut listed = Vec::new();
        for folder in SCRIPT_FOLDERS {
            let start = Path::new(source).join(folder);
            let mut pending = vec![(start, String::new())];
            while let Some((path, prefix)) = pending.pop() {
                let Ok(entries) = self.sys.list(&self.root.join(&path)) else {
                    continue;
                };
                for entry in entries {
                    let name = format!("{prefix}{}", entry.name);
                    if entry.kind == Kind::Folder {
                        pending.push((path.join(&entry.name), format!("{name}:")));
                    } else {
                        listed.push(outcome(
                            mise_path,
                            &name,
                            None,
                            to_port(format!(
                                "it is the script file {}, which mise reads as a task: write a task whose `run` is the file's path",
                                path.join(&entry.name).display()
                            )),
                        ));
                    }
                }
            }
        }
        listed.sort_by(|left, right| left.task.cmp(&right.task));
        self.view.tasks.append(&mut listed);
    }

    /// Checks every file that changed and writes them: the scripts first,
    /// so that no task names a file that is not there.
    fn finish(mut self) -> Result<ImportView, ImportError> {
        let changed = self.files.changed();
        for (path, text, _) in &changed {
            if let Some(problems) = problems(path, text) {
                return Err(ImportError::Invalid {
                    path: path.clone(),
                    problems,
                });
            }
        }
        for (path, content) in std::mem::take(&mut self.scripts) {
            let full = self.root.join(&path);
            if self.request.dry_run == DryRun::Off {
                self.sys
                    .write_new(&full, content.as_bytes())
                    .and_then(|_| self.sys.set_executable(&full, true))
                    .map_err(|source| ImportError::Io {
                        path: full.clone(),
                        source,
                    })?;
            }
            self.view.files.push(ChangedFile {
                path: path.into(),
                action: ChangeAction::Create,
            });
        }
        for (path, text, action) in changed {
            if self.request.dry_run == DryRun::Off {
                urepo_sys::replace(self.sys, &self.root.join(&path), text.as_bytes()).map_err(
                    |source| ImportError::Io {
                        path: self.root.join(&path),
                        source,
                    },
                )?;
            }
            self.view.files.push(ChangedFile { path, action });
        }
        self.view.summary = Summary::of(&self.view, self.missing_from_catalog);
        Ok(self.view)
    }
}

/// The problems of the file at `path` as it would be, or `None` when it
/// loads.
fn problems(path: &Path, text: &str) -> Option<Vec<Problem>> {
    if path == Path::new(Configuration::ROOT_FILE) {
        RootFile::parse(text).err()
    } else {
        ProjectFile::parse(text).err()
    }
}

/// The `[vars]` of a `mise.toml` that are strings, each with the variables
/// of `[vars]` it names replaced, so `"{{vars.compose}} --profile hub"`
/// holds the value of `compose`. A variable that holds another template, or
/// names itself through others, is left out.
fn plain_variables(mise: &DocumentMut) -> BTreeMap<String, String> {
    let mut written = BTreeMap::new();
    let table = mise.get("vars").and_then(Item::as_table_like);
    for (key, item) in table.into_iter().flat_map(|table| table.iter()) {
        if let Some(value) = item.as_str() {
            written.insert(key.to_owned(), value.to_owned());
        }
    }
    let mut resolved = BTreeMap::new();
    for name in written.keys() {
        resolve(name, &written, &mut resolved, &mut Vec::new());
    }
    resolved
}

/// The value of the variable `name` of `written` with the variables it
/// names replaced, kept in `resolved`, or `None` when it cannot be: it holds
/// another template, or it is among `visiting`, the variables whose values
/// are being resolved, so it names itself.
fn resolve(
    name: &str,
    written: &BTreeMap<String, String>,
    resolved: &mut BTreeMap<String, String>,
    visiting: &mut Vec<String>,
) -> Option<String> {
    if let Some(value) = resolved.get(name) {
        return Some(value.clone());
    }
    let text = written.get(name)?;
    if visiting.iter().any(|seen| seen == name) {
        return None;
    }
    visiting.push(name.to_owned());
    let mut named = BTreeMap::new();
    for other in mise_template::variables_named(text) {
        if let Some(value) = resolve(other, written, resolved, visiting) {
            named.insert(other.to_owned(), value);
        }
    }
    visiting.pop();
    let value = mise_template::render(text, &named).ok()?;
    resolved.insert(name.to_owned(), value.clone());
    Some(value)
}

/// Whether `value` is a relative path with a folder in it.
fn is_relative_path(value: &str) -> bool {
    value.contains('/')
        && !value.starts_with('/')
        && !value.contains("://")
        && !value.contains(char::is_whitespace)
}

fn to_port(reason: impl Into<String>) -> Outcome {
    Outcome::ToPort {
        reason: reason.into(),
    }
}

fn present(file: &Path, key: String) -> Outcome {
    Outcome::AlreadyPresent {
        file: file.to_path_buf(),
        key,
    }
}

fn translated(file: &Path, key: String) -> Outcome {
    Outcome::Translated {
        file: file.to_path_buf(),
        key,
    }
}

/// A task outcome that leaves the mise task as it is.
fn outcome(source: &Path, task: &str, address: Option<String>, outcome: Outcome) -> TaskOutcome {
    TaskOutcome {
        source: source.to_path_buf(),
        task: task.to_owned(),
        address,
        outcome,
        notes: Vec::new(),
    }
}
