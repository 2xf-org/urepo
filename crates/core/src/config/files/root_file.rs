//! The root file, `.urepo/urepo.toml`, as written. Besides the workspace
//! tables, it may hold any project-file table, making the workspace root a
//! project.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;
use urepo_sys::Platform;

use crate::config::files::project_file::{self, ProjectFile};
use crate::config::problem::{Problem, ProblemKind};
use crate::config::reader::{Reader, Section};
use crate::config::tables::after_key::{self, After};
use crate::config::tables::shared_tables;
use crate::model::{
    Environment, EnvironmentName, ExtensionName, GithubSettings, Size, StoreCredentials, ToolName,
    VariableName, Version, WorkspaceName,
};
use crate::model::{relative_path, runner_label};

/// Top-level tables accepted in the root file: workspace-only tables plus
/// [`project_file::PROJECT_TABLES`].
const TOP_KEYS: [&str; 12] = [
    "ambient",
    "workspace",
    "runner",
    "tools",
    "env",
    "store",
    "github",
    "environment",
    "project",
    "task",
    "stack",
    "release",
];
const WORKSPACE_KEYS: [&str; 5] = ["name", "urepo", "skip", "roots", "runner"];
const STORE_KEYS: [&str; 3] = ["remote", "keep", "credentials"];
const GITHUB_KEYS: [&str; 1] = ["check"];
const ENVIRONMENT_KEYS: [&str; 4] = ["source", "auto", "after", "github"];
const RUNNER_KEYS: [&str; 1] = ["platform"];

/// The root file of a workspace: `.urepo/urepo.toml` at the workspace
/// root, which holds a `[workspace]` table.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RootFile {
    /// `[workspace]`.
    pub workspace: WorkspaceTable,
    /// `[tools]`: the version of each tool every project uses.
    pub tools: BTreeMap<ToolName, Version>,
    /// `[env]`: the variables given to every task.
    pub variables: BTreeMap<VariableName, String>,
    /// `ambient`: the variables every task copies from the caller without
    /// hashing them.
    pub ambient: Vec<VariableName>,
    /// `[store]`.
    pub store: StoreTable,
    /// `[github]`.
    pub github: GithubSettings,
    /// Each `[runner.<label>]`: the platform of a runner label GitHub does
    /// not host, by label.
    pub runners: BTreeMap<String, Platform>,
    /// Each `[environment.N]`, in the order of the file.
    pub environments: Vec<EnvironmentTable>,
    /// The `[project]`, `[task.N]`, `[stack]` and `[release.N]` tables, when the file has any of them, which make the workspace root a
    /// project. Its `tools` and `variables` are empty: the root's are the
    /// workspace's, and so the root project's too.
    pub project: Option<ProjectFile>,
}

/// `[workspace]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkspaceTable {
    /// `name`.
    pub name: WorkspaceName,
    /// `urepo`: the exact version of `urepo`.
    pub urepo: Version,
    /// `skip`: the extensions that do not look for projects in this
    /// workspace, such as `uv`.
    pub skip: Option<Vec<ExtensionName>>,
    /// `roots`: path prefixes removed from project names.
    pub roots: Option<Vec<String>>,
    /// `runner`: the CI runner label of every task that names none.
    pub runner: Option<String>,
    /// The line of the table, for problems found against other files.
    #[serde(skip)]
    pub line: Option<usize>,
}

/// `[store]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StoreTable {
    /// `remote`: the address of the bucket.
    pub remote: Option<String>,
    /// `keep`: the size limit of the local store.
    pub keep: Option<Size>,
    /// `credentials`: how the jobs of continuous integration reach the
    /// bucket.
    pub credentials: Option<StoreCredentials>,
}

/// `[environment.N]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvironmentTable {
    /// `N`.
    pub name: EnvironmentName,
    /// `source`: the branch that feeds the first environment.
    pub source: Option<String>,
    /// `auto`: release every passing commit without a request.
    pub auto: Option<bool>,
    /// `after`: the environment before it.
    pub after: Option<EnvironmentName>,
    /// `github`: its name in GitHub, when that is not its own.
    pub github: Option<String>,
    /// The line of the table.
    #[serde(skip)]
    pub line: Option<usize>,
}

impl EnvironmentTable {
    /// The environment with default values applied.
    #[must_use]
    pub fn to_environment(&self) -> Environment {
        Environment {
            name: self.name.clone(),
            source: self.source.clone(),
            auto: self.auto.unwrap_or(false),
            after: self.after.clone(),
            github: self.github.clone(),
        }
    }
}

impl RootFile {
    /// Reads a root file.
    ///
    /// # Errors
    ///
    /// Every problem of the file, when it has any: an unknown key, a value of
    /// the wrong type, a missing required key, or a broken rule such as an
    /// environment chain without exactly one `source`. Project tables are read
    /// with the same rules as a project file.
    pub fn parse(source: &str) -> Result<Self, Vec<Problem>> {
        let mut reader = Reader::new(source);
        let Some(document) = reader.document() else {
            return Err(reader.into_problems());
        };
        let top = Reader::top(&document);
        reader.known_keys(&top, &TOP_KEYS);
        let workspace = reader.section(&top, "workspace");
        let workspace = reader.require(&top, "workspace", workspace);
        let workspace = workspace.and_then(|section| read_workspace(&mut reader, &section));
        let tools = shared_tables::read_tools(&mut reader, &top);
        let variables = shared_tables::read_variables(&mut reader, &top);
        let ambient = reader.parsed_list(&top, "ambient").unwrap_or_default();
        let store = read_store(&mut reader, &top);
        let github = read_github(&mut reader, &top);
        let runners = read_runners(&mut reader, &top);
        let environments = read_environments(&mut reader, &top);
        check_chain(&mut reader, &environments);
        let project = project_file::PROJECT_TABLES
            .iter()
            .any(|key| top.table.contains_key(key))
            .then(|| ProjectFile::read(&mut reader, &top));
        reader.finish(workspace.map(|workspace| Self {
            workspace,
            tools,
            variables,
            ambient,
            store,
            github,
            runners,
            environments,
            project,
        }))
    }

    /// The environments in chain order, from the one with `source`. The
    /// chain of a parsed file is well formed.
    #[must_use]
    pub fn chain(&self) -> Vec<&EnvironmentTable> {
        let mut chain = Vec::with_capacity(self.environments.len());
        let mut next = self
            .environments
            .iter()
            .find(|environment| environment.source.is_some());
        while let Some(environment) = next {
            chain.push(environment);
            next = self
                .environments
                .iter()
                .find(|candidate| candidate.after.as_ref() == Some(&environment.name));
        }
        chain
    }

    /// The environment named `name`.
    #[must_use]
    pub fn environment(&self, name: &EnvironmentName) -> Option<&EnvironmentTable> {
        self.environments
            .iter()
            .find(|environment| environment.name == *name)
    }
}

/// Reads `[workspace]`.
fn read_workspace(reader: &mut Reader<'_>, section: &Section<'_>) -> Option<WorkspaceTable> {
    reader.known_keys(section, &WORKSPACE_KEYS);
    let name = reader.parsed(section, "name");
    let name = reader.require(section, "name", name);
    let urepo = reader.parsed(section, "urepo");
    let urepo = reader.require(section, "urepo", urepo);
    let skip: Option<Vec<ExtensionName>> = reader.parsed_list(section, "skip");
    if let Some(skip) = &skip {
        let unique: BTreeSet<&ExtensionName> = skip.iter().collect();
        if unique.len() != skip.len() {
            reader.invalid(section, "skip", "each extension is named once");
        }
    }
    let roots = reader.strings(section, "roots");
    for root in roots.iter().flatten() {
        if relative_path::check(root).is_err() {
            reader.invalid(
                section,
                "roots",
                format!("`{root}` is not a folder path relative to the workspace root, without a trailing `/`"),
            );
        }
    }
    let runner = reader.string(section, "runner");
    Some(WorkspaceTable {
        name: name?,
        urepo: urepo?,
        skip,
        roots,
        runner,
        line: section.line,
    })
}

/// Reads `[store]`.
fn read_store(reader: &mut Reader<'_>, top: &Section<'_>) -> StoreTable {
    let Some(section) = reader.section(top, "store") else {
        return StoreTable::default();
    };
    reader.known_keys(&section, &STORE_KEYS);
    let credentials = match reader.string(&section, "credentials").as_deref() {
        None => None,
        Some("roles") => Some(StoreCredentials::Roles),
        Some("keys") => Some(StoreCredentials::Keys),
        Some(_) => {
            reader.invalid(&section, "credentials", "it is `\"roles\"` or `\"keys\"`");
            None
        }
    };
    StoreTable {
        remote: reader.string(&section, "remote"),
        keep: reader.parsed(&section, "keep"),
        credentials,
    }
}

/// Reads `[github]`.
fn read_github(reader: &mut Reader<'_>, top: &Section<'_>) -> GithubSettings {
    let Some(section) = reader.section(top, "github") else {
        return GithubSettings::default();
    };
    reader.known_keys(&section, &GITHUB_KEYS);
    let check = reader.string(&section, "check");
    if check.as_deref().is_some_and(|name| !is_display_name(name)) {
        reader.invalid(
            &section,
            "check",
            "a job name is one line of printable characters, without `\"`, `\\` or `$`",
        );
    }
    GithubSettings { check }
}

/// Whether `name` can be written into a workflow as it is: one line that is
/// not blank, without a character that a YAML string or a workflow
/// expression reads as syntax.
fn is_display_name(name: &str) -> bool {
    !name.trim().is_empty()
        && name
            .chars()
            .all(|character| !character.is_control() && !matches!(character, '"' | '\\' | '$'))
}

/// Reads each `[runner.<label>]`.
fn read_runners(reader: &mut Reader<'_>, top: &Section<'_>) -> BTreeMap<String, Platform> {
    let mut runners = BTreeMap::new();
    for (label, section) in reader.sections(top, "runner") {
        reader.known_keys(&section, &RUNNER_KEYS);
        if !runner_label::is_plain(label) {
            reader.invalid(
                &section,
                label,
                "a runner label holds only letters, digits, `-`, `_` and `.`",
            );
        }
        let text = reader.string(&section, "platform");
        let Some(text) = reader.require(&section, "platform", text) else {
            continue;
        };
        match text.parse() {
            Ok(platform) => {
                runners.insert(label.to_owned(), platform);
            }
            Err(error) => reader.invalid(&section, "platform", format!("{error}")),
        }
    }
    runners
}

/// Reads each `[environment.N]`.
fn read_environments(reader: &mut Reader<'_>, top: &Section<'_>) -> Vec<EnvironmentTable> {
    let mut environments = Vec::new();
    for (key, section) in reader.sections(top, "environment") {
        reader.known_keys(&section, &ENVIRONMENT_KEYS);
        let name: Option<EnvironmentName> = reader.parse_text(&section, key, key);
        let source = reader.string(&section, "source");
        let auto = reader.boolean(&section, "auto");
        let after = match after_key::read(reader, &section) {
            Some(After::Environment(name)) => Some(name),
            Some(After::Nothing) => {
                reader.invalid(
                    &section,
                    "after",
                    "only a project's release table sets `after = false`",
                );
                None
            }
            None => None,
        };
        let github = reader.string(&section, "github");
        if github
            .as_deref()
            .is_some_and(|name| !runner_label::is_plain(name))
        {
            reader.invalid(
                &section,
                "github",
                "a GitHub environment name holds only letters, digits, `-`, `_` and `.`",
            );
        }
        if let Some(name) = name {
            environments.push(EnvironmentTable {
                name,
                source,
                auto,
                after,
                github,
                line: section.line,
            });
        }
    }
    environments
}

/// Records every way the environments fail to form one chain: exactly one
/// names a `source`, every other names an existing environment in `after`,
/// no two follow the same one, and each is reachable from the first.
fn check_chain(reader: &mut Reader<'_>, environments: &[EnvironmentTable]) {
    for (environment, key, reason) in chain_problems(environments) {
        reader.report(
            environment.line,
            ProblemKind::Invalid {
                key: format!("environment.{}.{key}", environment.name),
                reason,
            },
        );
    }
}

/// The problems of the chain, each with its environment and key.
fn chain_problems(
    environments: &[EnvironmentTable],
) -> Vec<(&EnvironmentTable, &'static str, String)> {
    let mut problems = Vec::new();
    let sources: Vec<&EnvironmentTable> = environments
        .iter()
        .filter(|environment| environment.source.is_some())
        .collect();
    match (environments.first(), sources.as_slice()) {
        (Some(first), []) => problems.push((
            first,
            "source",
            "exactly one environment names the branch that feeds it in `source`".to_owned(),
        )),
        (_, [first, extras @ ..]) => {
            for extra in extras {
                let reason = format!(
                    "only one environment has a `source`, and `{}` has one",
                    first.name
                );
                problems.push((*extra, "source", reason));
            }
        }
        (None, []) => {}
    }
    let mut followed: BTreeMap<&EnvironmentName, &EnvironmentName> = BTreeMap::new();
    for environment in environments {
        match (&environment.source, &environment.after) {
            (Some(_), Some(_)) => problems.push((
                environment,
                "after",
                "the environment with `source` follows no other".to_owned(),
            )),
            (Some(_), None) => {}
            (None, None) => problems.push((
                environment,
                "after",
                "every environment but the first names the one before it in `after`".to_owned(),
            )),
            (None, Some(after)) => {
                if environments.iter().all(|other| other.name != *after) {
                    problems.push((
                        environment,
                        "after",
                        format!("`{after}` names no environment"),
                    ));
                } else if let Some(earlier) = followed.insert(after, &environment.name) {
                    let reason = format!(
                        "environments form one chain, and `{earlier}` already follows `{after}`"
                    );
                    problems.push((environment, "after", reason));
                }
            }
        }
    }
    if problems.is_empty()
        && let [first] = sources.as_slice()
    {
        let mut reached: BTreeSet<&EnvironmentName> = BTreeSet::from([&first.name]);
        let mut current = &first.name;
        while let Some(next) = followed.get(current) {
            reached.insert(next);
            current = next;
        }
        for environment in environments {
            if !reached.contains(&environment.name) {
                let reason = format!(
                    "`{}` is not reached from `{}`, so the environments form a cycle",
                    environment.name, first.name
                );
                problems.push((environment, "after", reason));
            }
        }
    }
    problems
}
