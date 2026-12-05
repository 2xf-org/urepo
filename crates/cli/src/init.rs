//! `urepo init`: write `urepo.toml` and the workflows of the forge.
//!
//! In a repository with no `urepo.toml`, it finds the projects, and writes
//! the file at the top of the git repository with the check tasks that the
//! projects have. In every repository, it writes each workflow that is not
//! there or that is behind the file, and leaves each one that agrees. It
//! never changes a file that it did not write. When it writes a deploy
//! workflow for the first time, it says how to set the forge so that only
//! `main` deploys.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Serialize;
use urepo_api::{FILE, ForgeFile, ForgeRule, Project};
use urepo_core::git;
use urepo_sys::{BoxFuture, Error, Sys};

use crate::arguments::Arguments;
use crate::command::{Command, Opt};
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
    /// `wrote` for a file that was not there, and `updated` for one that
    /// was behind.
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
    let top = git::Repository::top(sys, &started)
        .await
        .map_err(|_| Failure::usage("this folder is not in a git repository\n  fix: git init"))?;
    let new = !has_file(sys, &started, &top)?;
    let file = top.join(FILE);
    if new {
        sys.write_new(&file, start_of_file(&top).as_bytes())?;
    }
    let result = write(sys, new).await;
    if new && result.is_err() {
        sys.remove(&file)?;
    }
    result
}

/// Finds the projects, writes the file when `new`, and writes the
/// workflows.
async fn write(sys: &dyn Sys, new: bool) -> Result<InitView, Failure> {
    let repository = Repository::open(sys).await?;
    let mut projects = repository.projects.clone();
    for deploy in projects
        .iter_mut()
        .filter_map(|project| project.deploy.as_mut())
    {
        let extension = deploy
            .extension
            .as_deref()
            .and_then(|name| repository.extensions.deploy(name));
        if let Some(extension) = extension {
            deploy.commands.secrets.extend(extension.secrets());
        }
    }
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
        let text = format!(
            "{}{}",
            start_of_file(&repository.root),
            check_table(&repository.projects)
        );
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
    let rules = written
        .iter()
        .any(|row| row.state == "wrote" && row.file != FILE)
        .then(|| repository.extensions.forge.rules(&repository.config))
        .flatten();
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

/// The name of the repository at `root`, and the version of this urepo.
fn start_of_file(root: &Path) -> String {
    let name = root
        .file_name()
        .map_or_else(|| "repository".into(), |name| name.to_string_lossy());
    format!(
        "name  = \"{name}\"\nurepo = \"{}\"\n",
        env!("CARGO_PKG_VERSION")
    )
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
