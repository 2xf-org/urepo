//! `urepo init`: write `urepo.toml` and the workflows of the forge.
//!
//! In a repository with no `urepo.toml`, it finds the projects, and writes
//! the file at the top of the git repository with the check tasks that the
//! projects have. In every repository, it writes each workflow that is not
//! there or that is behind the file, leaves each one that agrees, and
//! removes each one that it wrote and that the file no longer needs. It
//! never changes a file that it did not write. It says how to set the forge
//! so that only `main` deploys when it writes a workflow for the first time,
//! and when the forge does not confirm that an environment accepts only
//! `main` behind a protected `main`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use urepo_api::{FILE, ForgeFile, ForgeRule, Project};
use urepo_core::git;
use urepo_sys::{BoxFuture, Error, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
use crate::extensions;
use crate::failure::Failure;
use crate::render::report::{Outcome, Report};
use crate::render::table::Table;
use crate::repository::Repository;

/// `urepo init`.
pub(crate) const COMMAND: Command = Command {
    name: "init",
    summary: "Set up urepo in a repository",
    help: HELP,
    options: &[Opt::flag("--json")],
    run: start,
};

/// `urepo init --help`.
const HELP: &str = concat!(
    "Set up urepo in a repository.\n",
    "\n",
    "Usage: urepo init [options]\n",
    "\n",
    "Options:\n",
    "  --json       Print the result as JSON\n",
    "  -h, --help   Show help\n",
);

/// The tasks that a new file names in `[check]`, in this order, when a
/// project has them.
const CHECK_TASKS: [&str; 3] = ["build", "test", "lint"];

fn start<'a>(sys: &'a dyn Sys, arguments: &'a Arguments) -> BoxFuture<'a, Outcome> {
    Box::pin(async move {
        let view = init(sys).await?;
        Ok(if arguments.json() {
            Report::json(&view)
        } else {
            Report::of(text(&view))
        })
    })
}

/// What `urepo init` shows: the projects that it found in a new repository,
/// each file that it wrote, and the rules of the forge to set.
#[derive(Serialize)]
struct InitView {
    /// The projects, or `None` when the repository already had its file.
    #[serde(skip_serializing_if = "Option::is_none")]
    projects: Option<Vec<ProjectRow>>,
    files: Vec<FileRow>,
    /// The sentence before the rules, or `None` when there is no rule to
    /// set.
    #[serde(skip_serializing_if = "Option::is_none")]
    heading: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rules: Vec<RuleRow>,
}

#[derive(Serialize)]
struct ProjectRow {
    project: String,
    lang: String,
    needs: Vec<NeedRow>,
}

#[derive(Serialize)]
struct NeedRow {
    project: String,
    from: String,
}

#[derive(Serialize)]
struct FileRow {
    file: String,
    /// `wrote` for a file that was not there, `updated` for one that was
    /// behind, and `removed` for one that the file no longer needs.
    state: &'static str,
}

#[derive(Serialize)]
struct RuleRow {
    rule: String,
    place: String,
}

/// Runs `urepo init`.
async fn init(sys: &dyn Sys) -> Result<InitView, Failure> {
    let started = sys.current_folder()?;
    let top = git::Repository::top(sys, &started).await.map_err(|_| {
        Failure::usage(
            "this folder is not in a git repository\n  fix: cd into the repository, or git init",
        )
    })?;
    let new = !has_file(sys, &started, &top)?;
    let file = top.join(FILE);
    let name = git::Repository::name(sys, &top).await.unwrap_or_else(|| {
        top.file_name().map_or_else(
            || "repository".to_owned(),
            |name| name.to_string_lossy().into_owned(),
        )
    });
    let start = start_of_file(&name);
    if new {
        sys.write_new(&file, start.as_bytes())?;
    }
    let result = write(sys, new, &start).await;
    if new && result.is_err() {
        sys.remove(&file)?;
    }
    result
}

/// Finds the projects, writes the file when `new`, starting with `start`,
/// and writes the workflows.
async fn write(sys: &dyn Sys, new: bool, start: &str) -> Result<InitView, Failure> {
    let repository = Repository::open(sys).await?;
    let projects = extensions::with_deploy_secrets(&repository.projects, &repository.extensions);
    let files = repository
        .extensions
        .forge
        .checks(sys, &repository.config, &projects)
        .map_err(|error| Failure::failed(error.to_string()))?;
    let mut changes = Vec::new();
    for file in &files {
        if let Some(state) = change(sys, &repository.root, file)? {
            changes.push((file, state));
        }
    }
    let mut written = Vec::new();
    if new {
        let path = repository.root.join(FILE);
        let text = format!("{start}{}", check_table(&repository.projects));
        urepo_sys::replace(sys, &path, text.as_bytes())?;
        written.push(FileRow {
            file: FILE.to_owned(),
            state: "wrote",
        });
    }
    for (file, state) in changes {
        urepo_sys::replace(sys, &repository.root.join(&file.path), file.text.as_bytes())?;
        written.push(FileRow {
            file: file.path.clone(),
            state,
        });
    }
    for path in left_over(sys, &repository.root, &files)? {
        sys.remove(&repository.root.join(&path))?;
        written.push(FileRow {
            file: path,
            state: "removed",
        });
    }
    let wrote = written
        .iter()
        .any(|row| row.state == "wrote" && row.file != FILE);
    let rules = if wrote || !confirmed(sys, &repository).await {
        repository.extensions.forge.rules(&repository.config)
    } else {
        None
    };
    Ok(InitView {
        projects: new.then(|| repository.projects.iter().map(project_row).collect()),
        files: written,
        heading: rules.as_ref().map(|rules| rules.heading.clone()),
        rules: rules
            .map(|rules| rules.rules.into_iter().map(rule_row).collect())
            .unwrap_or_default(),
    })
}

/// Whether a `urepo.toml` is in `started` or a folder above it, up to `top`.
fn has_file(sys: &dyn Sys, started: &Path, top: &Path) -> Result<bool, Failure> {
    for folder in started.ancestors() {
        if sys.metadata(&folder.join(FILE))?.is_some() {
            return Ok(true);
        }
        if folder == top {
            break;
        }
    }
    Ok(false)
}

/// Whether the forge confirms that each environment of the file accepts
/// only `main`, behind a protected `main`. A forge that does not answer
/// confirms nothing.
async fn confirmed(sys: &dyn Sys, repository: &Repository) -> bool {
    for environment in &repository.config.environments {
        let answer = repository
            .extensions
            .forge
            .only_main(sys, &environment.name)
            .await;
        if answer.is_err() {
            return false;
        }
    }
    true
}

/// Each workflow beside `files` that urepo wrote, with the first line of
/// the files that it writes there, and that is not one of `files`, by its
/// path from `root`.
///
/// # Errors
///
/// When the folder cannot be read.
pub(crate) fn left_over(
    sys: &dyn Sys,
    root: &Path,
    files: &[ForgeFile],
) -> Result<Vec<String>, Failure> {
    let mut found = Vec::new();
    let Some(first) = files.first() else {
        return Ok(found);
    };
    let Some((folder, _)) = first.path.rsplit_once('/') else {
        return Ok(found);
    };
    let mark = first.text.lines().next().unwrap_or_default();
    let entries = match sys.list(&root.join(folder)) {
        Ok(entries) => entries,
        Err(Error::NotFound { .. }) => return Ok(found),
        Err(error) => return Err(error.into()),
    };
    for entry in entries {
        let path = format!("{folder}/{}", entry.name);
        let ours = files.iter().any(|file| file.path == path);
        if ours || !(entry.name.ends_with(".yml") || entry.name.ends_with(".yaml")) {
            continue;
        }
        let text = match sys.read(&root.join(&path)) {
            Ok(text) => text,
            Err(_) => continue,
        };
        if String::from_utf8_lossy(&text).lines().next() == Some(mark) {
            found.push(path);
        }
    }
    found.sort();
    Ok(found)
}

/// The start of a new file: the name of the repository, and the version of
/// this urepo.
fn start_of_file(name: &str) -> String {
    format!(
        "name  = {}\nurepo = \"{}\"\n",
        quoted(name),
        env!("CARGO_PKG_VERSION")
    )
}

/// `text` as a TOML string.
fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' => quoted.push_str("\\\""),
            '\\' => quoted.push_str("\\\\"),
            character if character.is_control() => {
                let _ = write!(quoted, "\\u{:04X}", u32::from(character));
            }
            character => quoted.push(character),
        }
    }
    quoted.push('"');
    quoted
}

/// `[check]` with each of [`CHECK_TASKS`] that a project has, or nothing
/// when no project has one.
fn check_table(projects: &[Project]) -> String {
    let tasks: Vec<String> = CHECK_TASKS
        .iter()
        .filter(|name| projects.iter().any(|project| project.task(name).is_some()))
        .map(|name| format!("\"{name}\""))
        .collect();
    if tasks.is_empty() {
        String::new()
    } else {
        format!("\n[check]\ntasks = [{}]\n", tasks.join(", "))
    }
}

/// `wrote` when `file` is not there, `updated` when it is behind, and
/// `None` when it agrees.
///
/// # Errors
///
/// When a file is there that urepo did not write: its first line differs.
fn change(sys: &dyn Sys, root: &Path, file: &ForgeFile) -> Result<Option<&'static str>, Failure> {
    let path: PathBuf = root.join(&file.path);
    let old = match sys.read(&path) {
        Ok(old) => String::from_utf8_lossy(&old).into_owned(),
        Err(Error::NotFound { .. }) => return Ok(Some("wrote")),
        Err(error) => return Err(error.into()),
    };
    if old == file.text {
        return Ok(None);
    }
    if old.lines().next() != file.text.lines().next() {
        return Err(Failure::failed(format!(
            "{} is not a file that urepo wrote\n  fix: move {} to another name, then run urepo init",
            file.path, file.path
        )));
    }
    Ok(Some("updated"))
}

fn project_row(project: &Project) -> ProjectRow {
    ProjectRow {
        project: project.name.clone(),
        lang: project.lang.clone(),
        needs: project
            .needs
            .iter()
            .map(|link| NeedRow {
                project: link.project.clone(),
                from: link.from.clone(),
            })
            .collect(),
    }
}

fn rule_row(rule: ForgeRule) -> RuleRow {
    RuleRow {
        rule: rule.rule,
        place: rule.place,
    }
}

fn text(view: &InitView) -> String {
    if view.projects.is_none() && view.files.is_empty() && view.heading.is_none() {
        return "the workflows follow urepo.toml\n".to_owned();
    }
    let mut out = String::new();
    if let Some(projects) = &view.projects {
        let count = projects.len();
        let noun = if count == 1 { "project" } else { "projects" };
        let _ = writeln!(out, "found {count} {noun}");
        let mut table = Table::default();
        for row in projects {
            let mut cells = vec![row.project.clone(), row.lang.clone()];
            if !row.needs.is_empty() {
                let mut from: Vec<&str> = Vec::new();
                for need in &row.needs {
                    if !from.contains(&need.from.as_str()) {
                        from.push(&need.from);
                    }
                }
                cells.push(format!(
                    "needs {}",
                    row.needs
                        .iter()
                        .map(|need| need.project.as_str())
                        .collect::<Vec<_>>()
                        .join(" ")
                ));
                cells.push(format!("({})", from.join(", ")));
            }
            table.push(cells);
        }
        out.push_str(&indented(&table.render()));
        out.push('\n');
    }
    for row in &view.files {
        let _ = writeln!(out, "{} {}", row.state, row.file);
    }
    if let Some(heading) = &view.heading {
        let mut table = Table::default();
        for row in &view.rules {
            table.push([row.rule.clone(), row.place.clone()]);
        }
        out.push('\n');
        out.push_str(heading);
        out.push('\n');
        out.push_str(&indented(&table.render()));
    }
    out
}

/// `lines` with two spaces before each line.
fn indented(lines: &str) -> String {
    lines.lines().map(|line| format!("  {line}\n")).collect()
}
