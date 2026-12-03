//! A project's `urepo.toml`, as written.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

use serde::Serialize;
use toml_edit::Value;

use crate::config::problem::Problem;
use crate::config::reader::{INSTANCES, RUN, Reader, Section};
use crate::config::tables::gate_table::GateTable;
use crate::config::tables::shared_tables;
use crate::config::tables::task_table::TaskTable;
use crate::model::{
    Environment, EnvironmentName, ExtensionName, Image, ImageName, InstanceName, Instances,
    Pattern, PortName, ProjectName, ReleaseTable, RolloutEntry, Stack, TaskName, TaskReference,
    ToolName, VariableName, Version, Wave, runner_label,
};

/// The tables of a project file, and `ambient`, which it refuses with its own
/// message.
const TOP_KEYS: [&str; 8] = [
    "ambient", "project", "tools", "env", "task", "image", "stack", "release",
];
/// The tables of a project file that only a project holds; `[tools]` and
/// `[env]` are the other two, which a root file holds as the workspace's.
pub(crate) const PROJECT_TABLES: [&str; 5] = ["project", "task", "image", "stack", "release"];
const PROJECT_KEYS: [&str; 3] = ["name", "depends", "requires"];
const IMAGE_KEYS: [&str; 3] = ["dockerfile", "target", "context"];
const STACK_KEYS: [&str; 4] = ["compose", "profiles", "ports", "build"];
const RELEASE_KEYS: [&str; 10] = [
    "use",
    "apply",
    "current",
    "plan",
    "prepare",
    "before",
    "finally",
    "instances",
    "rollout",
    "runner",
];

/// A file named `urepo.toml` in a project folder, without a `[workspace]`
/// table. A folder whose file has a `[project]` table is a project; a file
/// without one adds to a project an extension detects. The root file holds
/// the same tables when the workspace root is a project.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProjectFile {
    /// `[project]`.
    pub project: Option<ProjectTable>,
    /// `[tools]`: versions that replace the root's for this project.
    pub tools: BTreeMap<ToolName, Version>,
    /// `[env]`: variables given to the project's tasks.
    pub variables: BTreeMap<VariableName, String>,
    /// Each `[task.N]`, or `task.N = false`.
    pub tasks: BTreeMap<TaskName, TaskEntry>,
    /// Each `[image.N]`.
    pub images: BTreeMap<ImageName, ImageTable>,
    /// `[stack]`.
    pub stack: Option<StackTable>,
    /// Each `[release.N]`, in the order of the file.
    pub releases: Vec<ProjectReleaseTable>,
}

/// `[project]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ProjectTable {
    /// `name`, which replaces the name derived from the folder.
    pub name: Option<ProjectName>,
    /// `depends`: projects it depends on beyond what manifests state.
    pub depends: Option<Vec<ProjectName>>,
    /// `requires`: projects whose stacks must run with it.
    pub requires: Option<Vec<ProjectName>>,
}

/// A task of a project file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum TaskEntry {
    /// `[task.N]` with `run`: a task, which replaces an inferred task of the
    /// same name.
    Defined(Box<TaskTable>),
    /// `[task.N]` without `run`: keys that replace those of the task an
    /// extension infers under the same name, such as its `outputs`.
    Extended(Box<TaskTable>),
    /// `task.N = false`: removes the inferred task of that name.
    Removed,
}

/// `[image.N]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct ImageTable {
    /// `dockerfile`, relative to the project folder.
    pub dockerfile: Option<String>,
    /// `target`: the build stage.
    pub target: Option<String>,
    /// `context`: the files that enter the image.
    pub context: Option<Vec<Pattern>>,
}

impl ImageTable {
    /// The image named `name`, with default dockerfile and context applied.
    #[must_use]
    pub fn to_image(&self, name: ImageName) -> Image {
        Image {
            name,
            dockerfile: PathBuf::from(self.dockerfile.as_deref().unwrap_or("Dockerfile")),
            target: self.target.clone(),
            context: self.context.clone().unwrap_or_else(Pattern::defaults),
        }
    }
}

/// `[stack]`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct StackTable {
    /// `compose`: one file or a list, relative to the project folder.
    pub compose: Option<Vec<String>>,
    /// `profiles`: the compose profiles the stack turns on.
    pub profiles: Option<Vec<String>>,
    /// `ports`: the names of the published ports.
    pub ports: Option<Vec<PortName>>,
    /// `build`: whether `up` builds the images first.
    pub build: Option<bool>,
}

impl StackTable {
    /// The stack with default compose file, empty profiles and ports, and no
    /// build applied.
    #[must_use]
    pub fn to_stack(&self) -> Stack {
        let compose = match &self.compose {
            Some(files) => files.iter().map(PathBuf::from).collect(),
            None => vec![PathBuf::from("compose.yaml")],
        };
        Stack {
            compose,
            profiles: self.profiles.clone().unwrap_or_default(),
            ports: self.ports.clone().unwrap_or_default(),
            build: self.build.unwrap_or(false),
        }
    }
}

/// `[release.N]` of a project file.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ProjectReleaseTable {
    /// `N`: the environment.
    pub environment: EnvironmentName,
    /// `use`: the extension that supplies the release commands.
    #[serde(rename = "use")]
    pub extension: Option<ExtensionName>,
    /// `apply`: the command that releases one instance.
    pub apply: Option<String>,
    /// `current`: the command that prints the live commit.
    pub current: Option<String>,
    /// `plan`: the command that prints the steps.
    pub plan: Option<String>,
    /// `prepare`: tasks run in the release's checkout before `plan` and `apply`.
    pub prepare: Option<Vec<TaskReference>>,
    /// `before`: tasks run before the release.
    pub before: Option<Vec<TaskReference>>,
    /// `finally`: tasks run after the release, whatever its outcome.
    pub finally: Option<Vec<TaskReference>>,
    /// `instances`: a list of names or the path of a JSON file.
    pub instances: Option<Instances>,
    /// `rollout`: the waves.
    pub rollout: Option<Vec<Wave>>,
    /// `runner`: the runner label of the job that applies the release.
    pub runner: Option<String>,
    /// The gate keys that replace the environment's.
    #[serde(flatten)]
    pub gates: GateTable,
    /// The line of the table.
    #[serde(skip)]
    pub line: Option<usize>,
}

impl ProjectReleaseTable {
    /// The release table for `environment`, with default values applied and
    /// the environment's gate settings replaced where this table sets its own.
    #[must_use]
    pub fn to_release_table(&self, environment: &Environment) -> ReleaseTable {
        ReleaseTable {
            environment: self.environment.clone(),
            extension: self.extension.clone(),
            apply: self.apply.clone(),
            current: self.current.clone(),
            plan: self.plan.clone(),
            prepare: self.prepare.clone().unwrap_or_default(),
            before: self.before.clone().unwrap_or_default(),
            finally: self.finally.clone().unwrap_or_default(),
            instances: self.instances.clone().unwrap_or_default(),
            rollout: self.rollout.clone().unwrap_or_else(Wave::single),
            runner: self
                .runner
                .clone()
                .unwrap_or_else(|| runner_label::DEFAULT.to_owned()),
            gates: self.gates.over(&environment.gates),
        }
    }
}

impl ProjectFile {
    /// Reads a project file.
    ///
    /// # Errors
    ///
    /// Every problem of the file, when it has any.
    pub fn parse(source: &str) -> Result<Self, Vec<Problem>> {
        let mut reader = Reader::new(source);
        let Some(document) = reader.document() else {
            return Err(reader.into_problems());
        };
        let top = Reader::top(&document);
        reader.known_keys(&top, &TOP_KEYS);
        let mut file = Self::read(&mut reader, &top);
        file.tools = shared_tables::read_tools(&mut reader, &top);
        file.variables = shared_tables::read_variables(&mut reader, &top);
        if top.table.contains_key("ambient") {
            reader.invalid(
                &top,
                "ambient",
                "a project file names ambient variables only in its tasks: move these names to the `ambient` of each task that needs them",
            );
        }
        reader.finish(Some(file))
    }

    /// Reads the tables of [`PROJECT_TABLES`] at the top of a file, leaving
    /// `tools` and `variables` empty.
    pub(crate) fn read(reader: &mut Reader<'_>, top: &Section<'_>) -> Self {
        let project = reader
            .section(top, "project")
            .map(|section| read_project(reader, &section));
        let tasks = read_tasks(reader, top);
        let images = read_images(reader, top);
        let stack = reader
            .section(top, "stack")
            .map(|section| read_stack(reader, &section));
        let releases = read_releases(reader, top);
        Self {
            project,
            tools: BTreeMap::new(),
            variables: BTreeMap::new(),
            tasks,
            images,
            stack,
            releases,
        }
    }
}

/// Reads `[project]`.
fn read_project(reader: &mut Reader<'_>, section: &Section<'_>) -> ProjectTable {
    reader.known_keys(section, &PROJECT_KEYS);
    ProjectTable {
        name: reader.parsed(section, "name"),
        depends: reader.parsed_list(section, "depends"),
        requires: reader.parsed_list(section, "requires"),
    }
}

/// Reads each `[task.N]` and each `task.N = false`.
fn read_tasks(reader: &mut Reader<'_>, top: &Section<'_>) -> BTreeMap<TaskName, TaskEntry> {
    let mut tasks = BTreeMap::new();
    let Some(parent) = reader.section(top, "task") else {
        return tasks;
    };
    for (key, item) in parent.table.iter() {
        let name: Option<TaskName> = reader.parse_text(&parent, key, key);
        let entry = match item.as_value() {
            Some(Value::Boolean(removed)) if !*removed.value() => Some(TaskEntry::Removed),
            Some(Value::Boolean(_)) => {
                reader.invalid(
                    &parent,
                    key,
                    "a task is a table, or `false` to remove an inferred task",
                );
                None
            }
            _ => reader.as_section(&parent, key, item).map(|section| {
                let table = Box::new(TaskTable::read(reader, &section, false));
                if table.run.is_empty() {
                    TaskEntry::Extended(table)
                } else {
                    TaskEntry::Defined(table)
                }
            }),
        };
        if let (Some(name), Some(entry)) = (name, entry) {
            tasks.insert(name, entry);
        }
    }
    tasks
}

/// Reads each `[image.N]`.
fn read_images(reader: &mut Reader<'_>, top: &Section<'_>) -> BTreeMap<ImageName, ImageTable> {
    let mut images = BTreeMap::new();
    for (key, section) in reader.sections(top, "image") {
        reader.known_keys(&section, &IMAGE_KEYS);
        let name: Option<ImageName> = reader.parse_text(&section, key, key);
        let dockerfile = reader.string(&section, "dockerfile");
        if let Some(path) = &dockerfile {
            reader.check_path(&section, "dockerfile", path, "the project folder");
        }
        let image = ImageTable {
            dockerfile,
            target: reader.string(&section, "target"),
            context: reader.parsed_list(&section, "context"),
        };
        if let Some(name) = name {
            images.insert(name, image);
        }
    }
    images
}

/// Reads `[stack]`.
fn read_stack(reader: &mut Reader<'_>, section: &Section<'_>) -> StackTable {
    reader.known_keys(section, &STACK_KEYS);
    let compose = match reader.item(section, "compose") {
        Some(item) if item.is_str() => item.as_str().map(|file| vec![file.to_owned()]),
        Some(item) if item.is_array() => reader.strings(section, "compose"),
        Some(_) => {
            reader.wrong_type(section, "compose", RUN);
            None
        }
        None => None,
    };
    if let Some(files) = &compose
        && (files.is_empty() || files.iter().any(|file| file.trim().is_empty()))
    {
        reader.invalid(
            section,
            "compose",
            "a compose file or a list of them, at least one, none empty",
        );
    }
    StackTable {
        compose,
        profiles: reader.strings(section, "profiles"),
        ports: reader.parsed_list(section, "ports"),
        build: reader.boolean(section, "build"),
    }
}

/// Reads each `[release.N]`.
fn read_releases(reader: &mut Reader<'_>, top: &Section<'_>) -> Vec<ProjectReleaseTable> {
    let mut known: Vec<&str> = RELEASE_KEYS.to_vec();
    known.extend(GateTable::KEYS);
    let mut releases = Vec::new();
    for (key, section) in reader.sections(top, "release") {
        reader.known_keys(&section, &known);
        let environment: Option<EnvironmentName> = reader.parse_text(&section, key, key);
        let extension = reader.parsed(&section, "use");
        let apply = reader.string(&section, "apply");
        if reader.item(&section, "apply").is_none() && reader.item(&section, "use").is_none() {
            reader.missing(&section, "apply");
        }
        let current = reader.string(&section, "current");
        let plan = reader.string(&section, "plan");
        let prepare = reader.parsed_list(&section, "prepare");
        let before = reader.parsed_list(&section, "before");
        let finally = reader.parsed_list(&section, "finally");
        let instances = read_instances(reader, &section);
        let rollout = read_rollout(reader, &section, instances.as_ref());
        let runner = reader.string(&section, "runner");
        if let Some(label) = &runner
            && !runner_label::is_plain(label)
        {
            reader.invalid(
                &section,
                "runner",
                "a runner label holds only letters, digits, `-`, `_` and `.`",
            );
        }
        let gates = GateTable::read(reader, &section);
        if let Some(environment) = environment {
            releases.push(ProjectReleaseTable {
                environment,
                extension,
                apply,
                current,
                plan,
                prepare,
                before,
                finally,
                instances,
                rollout,
                runner,
                gates,
                line: section.line,
            });
        }
    }
    releases
}

/// Reads `instances`: a list of names, or the path of a JSON file.
fn read_instances(reader: &mut Reader<'_>, section: &Section<'_>) -> Option<Instances> {
    let item = reader.item(section, "instances")?;
    if let Some(path) = item.as_str() {
        if path.is_empty() {
            reader.invalid(section, "instances", "a path of instances is not empty");
            return None;
        }
        let path = path.to_owned();
        reader.check_path(section, "instances", &path, "the project folder");
        return Some(Instances::File(PathBuf::from(path)));
    }
    if item.as_array().is_none() {
        reader.wrong_type(section, "instances", INSTANCES);
        return None;
    }
    let names: Vec<InstanceName> = reader.parsed_list(section, "instances")?;
    let unique: BTreeSet<&InstanceName> = names.iter().collect();
    if names.is_empty() || unique.len() != names.len() {
        reader.invalid(
            section,
            "instances",
            "a list of instances names at least one, each once",
        );
        return None;
    }
    Some(Instances::Names(names))
}

/// Reads `rollout` and checks it against `instances`: every wave has at
/// least one entry, each instance and `*` appear at most once, and a listed
/// instance is one of `instances` when they are named in the table.
fn read_rollout(
    reader: &mut Reader<'_>,
    section: &Section<'_>,
    instances: Option<&Instances>,
) -> Option<Vec<Wave>> {
    let lists = reader.string_lists(section, "rollout")?;
    let mut waves = Vec::with_capacity(lists.len());
    let mut seen: BTreeSet<RolloutEntry> = BTreeSet::new();
    for list in &lists {
        let mut wave = Vec::with_capacity(list.len());
        for text in list {
            let entry: RolloutEntry = reader.parse_text(section, "rollout", text)?;
            if !seen.insert(entry.clone()) {
                reader.invalid(
                    section,
                    "rollout",
                    format!("`{entry}` is in more than one place of the rollout"),
                );
            }
            if let RolloutEntry::Instance(name) = &entry {
                match instances {
                    None | Some(Instances::Unnamed) => {
                        reader.invalid(
                            section,
                            "rollout",
                            format!("`{name}` is named, but the project has one unnamed instance"),
                        );
                    }
                    Some(Instances::Names(names)) if !names.contains(name) => {
                        reader.invalid(
                            section,
                            "rollout",
                            format!("`{name}` is not one of `instances`"),
                        );
                    }
                    Some(_) => {}
                }
            }
            wave.push(entry);
        }
        if wave.is_empty() {
            reader.invalid(
                section,
                "rollout",
                "every wave names at least one instance or `*`",
            );
        }
        waves.push(Wave { instances: wave });
    }
    if waves.is_empty() {
        reader.invalid(section, "rollout", "a rollout has at least one wave");
    }
    Some(waves)
}
