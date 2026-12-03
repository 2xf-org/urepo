//! The root file, `.urepo/urepo.toml`, as written. Besides the workspace
//! tables, it may hold any project-file table, making the workspace root a
//! project.

use std::collections::{BTreeMap, BTreeSet};

use serde::Serialize;

use crate::config::files::project_file::{self, ProjectFile};
use crate::config::problem::{Problem, ProblemKind};
use crate::config::reader::{Reader, Section};
use crate::config::tables::gate_table::{After, GateTable};
use crate::config::tables::shared_tables;
use crate::model::relative_path;
use crate::model::{
    Contract, ContractName, Environment, EnvironmentName, ExtensionName, Gates, ProjectName, Size,
    TaskAddress, ToolName, VariableName, Version, WorkspaceName,
};

/// Top-level tables accepted in the root file: workspace-only tables plus
/// [`project_file::PROJECT_TABLES`].
const TOP_KEYS: [&str; 12] = [
    "ambient",
    "workspace",
    "tools",
    "env",
    "store",
    "environment",
    "contract",
    "project",
    "task",
    "image",
    "stack",
    "release",
];
const WORKSPACE_KEYS: [&str; 4] = ["name", "urepo", "extensions", "roots"];
const STORE_KEYS: [&str; 3] = ["remote", "images", "keep"];
const CONTRACT_KEYS: [&str; 3] = ["paths", "binds", "check"];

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
    /// Each `[environment.N]`, in the order of the file.
    pub environments: Vec<EnvironmentTable>,
    /// Each `[contract.N]`, in the order of the file.
    pub contracts: Vec<ContractTable>,
    /// The `[project]`, `[task.N]`, `[image.N]`, `[stack]` and `[release.N]`
    /// tables, when the file has any of them, which make the workspace root a
    /// project. Its `tools`, `variables` and `ambient` are empty: the root's
    /// are the workspace's, and so the root project's too.
    pub project: Option<ProjectFile>,
}

/// `[workspace]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct WorkspaceTable {
    /// `name`.
    pub name: WorkspaceName,
    /// `urepo`: the exact version of `urepo`.
    pub urepo: Version,
    /// `extensions`: the extensions to enable, in order.
    pub extensions: Option<Vec<ExtensionName>>,
    /// `roots`: path prefixes removed from project names.
    pub roots: Option<Vec<String>>,
    /// The line of the table, for problems found against other files.
    #[serde(skip)]
    pub line: Option<usize>,
}

/// `[store]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StoreTable {
    /// `remote`: the address of the bucket.
    pub remote: Option<String>,
    /// `images`: the registry for image tasks.
    pub images: Option<String>,
    /// `keep`: the size limit of the local store.
    pub keep: Option<Size>,
}

/// `[environment.N]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct EnvironmentTable {
    /// `N`.
    pub name: EnvironmentName,
    /// `source`: the branch that feeds the first environment.
    pub source: Option<String>,
    /// `auto`: release every passing commit without a file.
    pub auto: Option<bool>,
    /// `pushes`: people push to the source branch without a pull request.
    pub pushes: Option<bool>,
    /// `after`, `soak`, `window`, `approvals` and `approvers`.
    #[serde(flatten)]
    pub gates: GateTable,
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
            pushes: self.pushes.unwrap_or(false),
            gates: self.gates.over(&Gates::default()),
        }
    }
}

/// `[contract.N]`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ContractTable {
    /// `N`.
    pub name: ContractName,
    /// `paths`: globs of the files that define the contract, relative to the
    /// workspace root.
    pub paths: Vec<String>,
    /// `binds`: the projects that must agree on it.
    pub binds: Vec<ProjectName>,
    /// `check`: the task whose trusted record declares a change compatible.
    pub check: Option<TaskAddress>,
}

impl ContractTable {
    /// The contract.
    #[must_use]
    pub fn to_contract(&self) -> Contract {
        Contract {
            name: self.name.clone(),
            paths: self.paths.clone(),
            binds: self.binds.clone(),
            check: self.check.clone(),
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
        let ambient = shared_tables::read_ambient(&mut reader, &top);
        let store = read_store(&mut reader, &top);
        let environments = read_environments(&mut reader, &top);
        check_chain(&mut reader, &environments);
        let contracts = read_contracts(&mut reader, &top);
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
            environments,
            contracts,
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
                .find(|candidate| candidate.gates.preceding() == Some(&environment.name));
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
    let extensions: Option<Vec<ExtensionName>> = reader.parsed_list(section, "extensions");
    if let Some(extensions) = &extensions {
        let unique: BTreeSet<&ExtensionName> = extensions.iter().collect();
        if unique.len() != extensions.len() {
            reader.invalid(section, "extensions", "each extension is named once");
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
    Some(WorkspaceTable {
        name: name?,
        urepo: urepo?,
        extensions,
        roots,
        line: section.line,
    })
}

/// Reads `[store]`.
fn read_store(reader: &mut Reader<'_>, top: &Section<'_>) -> StoreTable {
    let Some(section) = reader.section(top, "store") else {
        return StoreTable::default();
    };
    reader.known_keys(&section, &STORE_KEYS);
    StoreTable {
        remote: reader.string(&section, "remote"),
        images: reader.string(&section, "images"),
        keep: reader.parsed(&section, "keep"),
    }
}

/// Reads each `[environment.N]`.
fn read_environments(reader: &mut Reader<'_>, top: &Section<'_>) -> Vec<EnvironmentTable> {
    let mut known: Vec<&str> = vec!["source", "auto", "pushes"];
    known.extend(GateTable::KEYS);
    let mut environments = Vec::new();
    for (key, section) in reader.sections(top, "environment") {
        reader.known_keys(&section, &known);
        let name: Option<EnvironmentName> = reader.parse_text(&section, key, key);
        let source = reader.string(&section, "source");
        let auto = reader.boolean(&section, "auto");
        let pushes = reader.boolean(&section, "pushes");
        if pushes.is_some() && source.is_none() {
            reader.invalid(
                &section,
                "pushes",
                "only the environment with `source` says how its branch takes changes",
            );
        }
        let gates = GateTable::read(reader, &section);
        if gates.after == Some(After::Nothing) {
            reader.invalid(
                &section,
                "after",
                "only a project's release table sets `after = false`",
            );
        }
        if gates.approvals.unwrap_or(0) > 0 && gates.approvers.as_ref().is_none_or(Vec::is_empty) {
            reader.invalid(
                &section,
                "approvers",
                "approvals need approvers whose reviews count",
            );
        }
        if let Some(name) = name {
            environments.push(EnvironmentTable {
                name,
                source,
                auto,
                pushes,
                gates,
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
        match (&environment.source, environment.gates.preceding()) {
            (Some(_), Some(_)) => problems.push((
                environment,
                "after",
                "the environment with `source` follows no other".to_owned(),
            )),
            (Some(_), None) if environment.gates.soak.is_some() => problems.push((
                environment,
                "soak",
                "the first environment has no preceding environment to soak in".to_owned(),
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

/// Reads each `[contract.N]`.
fn read_contracts(reader: &mut Reader<'_>, top: &Section<'_>) -> Vec<ContractTable> {
    let mut contracts = Vec::new();
    for (key, section) in reader.sections(top, "contract") {
        reader.known_keys(&section, &CONTRACT_KEYS);
        let name: Option<ContractName> = reader.parse_text(&section, key, key);
        let paths = reader.strings(&section, "paths");
        let paths = reader.require(&section, "paths", paths);
        let binds: Option<Vec<ProjectName>> = reader.parsed_list(&section, "binds");
        let binds = reader.require(&section, "binds", binds);
        let check = reader.parsed(&section, "check");
        if paths.as_ref().is_some_and(Vec::is_empty) {
            reader.invalid(
                &section,
                "paths",
                "a contract names at least one file pattern",
            );
        }
        for path in paths.iter().flatten() {
            reader.check_path(&section, "paths", path, "the workspace");
        }
        if let Some(binds) = &binds {
            let unique: BTreeSet<&ProjectName> = binds.iter().collect();
            if unique.len() < 2 || unique.len() != binds.len() {
                reader.invalid(
                    &section,
                    "binds",
                    "a contract binds at least two projects, each named once",
                );
            }
        }
        if let (Some(name), Some(paths), Some(binds)) = (name, paths, binds) {
            contracts.push(ContractTable {
                name,
                paths,
                binds,
                check,
            });
        }
    }
    contracts
}
