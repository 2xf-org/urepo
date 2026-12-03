//! The stacks of one worktree: up, down, status and logs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use futures::future;
use urepo_sys::{Exit, Sys};

use crate::error::Error;
use crate::graph::{Graph, GraphError};
use crate::model::{DryRun, Project, ProjectName, VariableName};
use crate::stack::commands::follow_ending::FollowEnding;
use crate::stack::commands::stack_commands::StackCommands;
use crate::stack::commands::stack_down_view::StackDownView;
use crate::stack::commands::stack_logs_view::StackLogsView;
use crate::stack::commands::stack_status_view::{StackStatus, StackStatusView};
use crate::stack::commands::stack_up_view::{FollowStep, NetworkSteps, StackFailure, StackUpView};
use crate::stack::ports::naming;
use crate::stack::ports::port_assignment::{self, Ports};
use crate::stack::selection;
use crate::stack::sharing;
use crate::stack::stack_driver::{
    DriverError, StackAction, StackDriver, StackObserver, StackSpec, Volumes,
};
use crate::stack::stack_error::StackError;
use crate::stack::worktree::Worktree;

/// The name of the extension that drives stacks.
const COMPOSE: &str = "compose";

/// The names compose looks for an override file under, beside its compose
/// file, in its order.
const OVERRIDES: [&str; 4] = [
    "compose.override.yaml",
    "compose.override.yml",
    "docker-compose.override.yml",
    "docker-compose.override.yaml",
];

/// The stacks of the workspace of a graph, in the worktree that holds it.
pub struct Stacks<'call> {
    sys: &'call dyn Sys,
    graph: &'call Graph,
    driver: &'call dyn StackDriver,
    worktree: Worktree,
    /// The compose project of each project's stack.
    names: BTreeMap<ProjectName, String>,
}

impl<'call> Stacks<'call> {
    /// The stacks of `graph`, driven by `driver`.
    ///
    /// # Errors
    ///
    /// [`StackError::ComposeNotEnabled`] when the root file's `extensions`
    /// does not list `compose`.
    pub fn new(
        sys: &'call dyn Sys,
        graph: &'call Graph,
        driver: &'call dyn StackDriver,
    ) -> Result<Self, Error> {
        let enabled = graph.workspace().extensions.iter();
        if !enabled.into_iter().any(|name| name.as_str() == COMPOSE) {
            return Err(StackError::ComposeNotEnabled.into());
        }
        let worktree = Worktree::of(graph.workspace());
        Ok(Self {
            sys,
            graph,
            driver,
            names: sharing::compose_projects(graph, &worktree),
            worktree,
        })
    }

    /// The worktree whose stacks these are.
    #[must_use]
    pub fn worktree(&self) -> &Worktree {
        &self.worktree
    }

    /// `urepo stack up [target]`: starts the stacks of the selected projects and
    /// of the projects they require, transitively, each after the stacks it
    /// requires, and nothing else. A project without a `[stack]` table is
    /// skipped, though what it requires still starts. Each stack comes up
    /// with `up --wait` before the next starts. Without a target, the
    /// selection is the project that owns `current`, and what is inside it.
    ///
    /// Following the output is [`Stacks::follow`], which the command calls
    /// with [`StackUpView::followed`] once this returns.
    ///
    /// A stack that compose refuses to bring up ends the sequence and is the
    /// view's [`StackUpView::failure`]; the stacks that came up stay up.
    ///
    /// # Errors
    ///
    /// When the target selects nothing, no stack is among what it starts,
    /// projects require each other in a cycle, ports cannot be assigned,
    /// another program holds one of them, or the driver cannot run at all.
    ///
    /// # Panics
    ///
    /// Never: a target with no stack is refused before the first is read.
    pub async fn up(
        &self,
        target: Option<&str>,
        current: &Path,
        dry_run: DryRun,
    ) -> Result<StackUpView, Error> {
        let selected = self.graph.select_projects(target, current)?;
        let covered = selection::closure(self.graph, &selected)?;
        let projects: Vec<&Project> = covered
            .into_iter()
            .filter(|project| project.stack.is_some())
            .collect();
        if projects.is_empty() {
            return Err(no_stack(target).into());
        }
        let ports = port_assignment::assign(self.graph, &self.worktree)?;
        let variables = ports.as_ref().map(Ports::variables).unwrap_or_default();
        let specs: Vec<StackSpec> = projects
            .iter()
            .map(|project| self.spec(project, &variables))
            .collect();
        if dry_run == DryRun::Off
            && let Some(ports) = &ports
        {
            self.check_ports(&specs, ports).await?;
        }

        let first = specs.first().expect("a stack was selected");
        let mut stacks = Vec::with_capacity(specs.len());
        let mut started: Vec<ProjectName> = Vec::new();
        let mut failure = match dry_run {
            DryRun::Off => match self.driver.network(self.sys, first).await {
                Ok(()) => None,
                Err(source) => Some(refused(first, "create its network", source)?),
            },
            DryRun::On => None,
        };
        for spec in &specs {
            stacks.push(StackCommands {
                project: spec.project.clone(),
                compose_project: spec.name.clone(),
                commands: vec![self.driver.command(spec, StackAction::Up)],
            });
            if dry_run == DryRun::Off && failure.is_none() {
                match self.driver.up(self.sys, spec).await {
                    Ok(()) => started.push(spec.project.clone()),
                    Err(source) => failure = Some(refused(spec, "start", source)?),
                }
            }
        }

        let chosen: BTreeSet<&ProjectName> = selected.iter().map(|project| &project.name).collect();
        let follow = specs
            .iter()
            .filter(|spec| failure.is_none() && chosen.contains(&spec.project))
            .map(|spec| FollowStep {
                project: spec.project.clone(),
                command: self.driver.command(spec, StackAction::Follow),
            })
            .collect();
        Ok(StackUpView {
            v: 1,
            dry_run,
            network: NetworkSteps {
                find: self.driver.command(first, StackAction::FindNetwork),
                create: self.driver.command(first, StackAction::Network),
            },
            worktree: self.worktree.clone(),
            block: ports.as_ref().map(|ports| ports.block),
            ports: ports.map(|ports| ports.assignments).unwrap_or_default(),
            stacks,
            started,
            failure,
            follow,
        })
    }

    /// `urepo stack down [target]`: stops the stack of each project the target
    /// selects, or every stack of this worktree without a target, after the
    /// stacks that require it. With [`Volumes::DeleteConfirmed`] the data of
    /// the stacks is deleted too.
    ///
    /// A project whose stack shares its compose project stops with its own
    /// profiles. Without a target, a shared compose project stops once, at its
    /// first project, with the profiles of all of them.
    ///
    /// # Errors
    ///
    /// When the target selects nothing, no selected project has a stack, or
    /// compose refuses a stack.
    pub async fn down(
        &self,
        target: Option<&str>,
        volumes: Volumes,
        dry_run: DryRun,
    ) -> Result<StackDownView, Error> {
        let (selected, covered) = match target {
            Some(_) => {
                let selected = self.graph.select_projects(target, Path::new(""))?;
                let covered = selection::closure(self.graph, &selected)?;
                (selected, covered)
            }
            None => {
                let all: Vec<&Project> = self.graph.projects().collect();
                let covered = selection::closure(self.graph, &all)?;
                (all, covered)
            }
        };
        let chosen: BTreeSet<&ProjectName> = selected.iter().map(|project| &project.name).collect();
        let projects: Vec<&Project> = covered
            .into_iter()
            .rev()
            .filter(|project| project.stack.is_some() && chosen.contains(&project.name))
            .collect();
        if projects.is_empty() {
            return Err(no_stack(target).into());
        }
        let variables = self.port_variables()?;
        let mut stacks = Vec::with_capacity(projects.len());
        let mut stopped: BTreeSet<String> = BTreeSet::new();
        for project in projects {
            let mut spec = self.spec(project, &variables);
            if target.is_none() {
                if !stopped.insert(spec.name.clone()) {
                    continue;
                }
                spec.profiles = self.shared_profiles(&spec.name);
            }
            stacks.push(StackCommands {
                project: spec.project.clone(),
                compose_project: spec.name.clone(),
                commands: vec![self.driver.command(&spec, StackAction::Down(volumes))],
            });
            if dry_run == DryRun::Off {
                let down = self.driver.down(self.sys, &spec, volumes).await;
                down.map_err(|source| failed(&spec, "stop", source))?;
            }
        }
        Ok(StackDownView {
            v: 1,
            dry_run,
            worktree: self.worktree.clone(),
            volumes,
            stacks,
        })
    }

    /// `urepo stack status`: the running services of every stack of this
    /// worktree, with their health and the addresses they publish. A service
    /// of a shared compose project is listed under the first of its projects
    /// that sees it.
    ///
    /// # Errors
    ///
    /// When compose cannot list a stack's services.
    pub async fn status(&self) -> Result<StackStatusView, Error> {
        let variables = self.port_variables()?;
        let specs: Vec<StackSpec> = self
            .graph
            .projects()
            .filter(|project| project.stack.is_some())
            .map(|project| self.spec(project, &variables))
            .collect();
        let listings = specs.iter().map(|spec| async move {
            let services = self.driver.services(self.sys, spec).await;
            let services = services.map_err(|source| failed(spec, "list its services", source))?;
            Ok::<_, StackError>(StackStatus {
                project: spec.project.clone(),
                compose_project: spec.name.clone(),
                services,
            })
        });
        let mut stacks: Vec<StackStatus> = future::try_join_all(listings).await?;
        let mut listed: BTreeSet<(String, String)> = BTreeSet::new();
        for stack in &mut stacks {
            stack.services.retain(|service| {
                listed.insert((stack.compose_project.clone(), service.name.clone()))
            });
        }
        Ok(StackStatusView {
            v: 1,
            worktree: self.worktree.clone(),
            stacks,
        })
    }

    /// Passes the output of the stacks of `projects` to `observer` until they
    /// end, or until the caller drops the future, and says how following
    /// each one ended, in the order of `projects`.
    ///
    /// # Errors
    ///
    /// When a project is unknown or has no stack, or the driver cannot run
    /// at all. Compose refusing to follow a stack is that stack's ending.
    pub async fn follow(
        &self,
        projects: &[ProjectName],
        observer: &dyn StackObserver,
    ) -> Result<Vec<FollowEnding>, Error> {
        let variables = self.port_variables()?;
        let mut specs = Vec::with_capacity(projects.len());
        for name in projects {
            specs.push(self.spec(self.stack_project(name)?, &variables));
        }
        let runs = specs.iter().map(|spec| self.follow_spec(spec, observer));
        future::try_join_all(runs).await
    }

    /// `urepo stack logs <project>`: follows the output of one stack, and says
    /// how following ended.
    ///
    /// # Errors
    ///
    /// When `project` is not a project or has no stack, or the driver cannot
    /// run at all.
    pub async fn logs(
        &self,
        project: &str,
        observer: &dyn StackObserver,
        dry_run: DryRun,
    ) -> Result<StackLogsView, Error> {
        let name: ProjectName = project
            .parse()
            .map_err(|source| GraphError::Target { source })?;
        let found = self.stack_project(&name)?;
        let variables = match dry_run {
            DryRun::Off => self.port_variables()?,
            DryRun::On => BTreeMap::new(),
        };
        let spec = self.spec(found, &variables);
        let ending = match dry_run {
            DryRun::Off => Some(self.follow_spec(&spec, observer).await?),
            DryRun::On => None,
        };
        Ok(StackLogsView {
            v: 1,
            dry_run,
            project: name,
            compose_project: spec.name.clone(),
            command: self.driver.command(&spec, StackAction::Follow),
            ending,
        })
    }

    /// Follows one stack specification and converts compose refusal into a
    /// [`FollowEnding::Failed`].
    async fn follow_spec(
        &self,
        spec: &StackSpec,
        observer: &dyn StackObserver,
    ) -> Result<FollowEnding, Error> {
        let project = &spec.project;
        let sink = move |chunk| observer.output(project, chunk);
        match self.driver.follow(self.sys, spec, &sink).await {
            Ok(()) => Ok(FollowEnding::Stopped),
            Err(source) => {
                let failure = refused(spec, "follow its output", source)?;
                Ok(FollowEnding::Failed {
                    reason: failure.reason,
                })
            }
        }
    }

    /// The port variables of this worktree.
    fn port_variables(&self) -> Result<BTreeMap<String, String>, StackError> {
        Ok(port_assignment::assign(self.graph, &self.worktree)?
            .map(|ports| ports.variables())
            .unwrap_or_default())
    }

    /// Refuses to start `specs` when another program holds one of their
    /// ports. A port their running services publish is theirs already.
    async fn check_ports(&self, specs: &[StackSpec], ports: &Ports) -> Result<(), StackError> {
        let listings = future::join_all(
            specs
                .iter()
                .map(|spec| self.driver.services(self.sys, spec)),
        )
        .await;
        let published: BTreeSet<u16> = listings
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|service| service.addresses)
            .filter_map(|address| address.rsplit_once(':')?.1.parse().ok())
            .collect();
        let starting: BTreeSet<&ProjectName> = specs.iter().map(|spec| &spec.project).collect();
        let clash = ports.assignments.iter().find(|assignment| {
            starting.contains(&assignment.project)
                && !published.contains(&assignment.port)
                && self.sys.port_in_use(assignment.port)
        });
        match clash {
            Some(assignment) => Err(StackError::PortInUse {
                port: assignment.port,
                name: format!("{}:{}", assignment.project, assignment.name),
                variable: assignment.variable.clone(),
            }),
            None => Ok(()),
        }
    }

    /// The project named `name`, which must have a stack.
    fn stack_project(&self, name: &ProjectName) -> Result<&'call Project, Error> {
        let project = self
            .graph
            .project(name)
            .ok_or_else(|| GraphError::NoProject {
                target: name.to_string(),
            })?;
        if project.stack.is_none() {
            return Err(no_stack(Some(name.as_str())).into());
        }
        Ok(project)
    }

    /// What the driver needs to run the stack of `project`.
    fn spec(&self, project: &Project, variables: &BTreeMap<String, String>) -> StackSpec {
        let stack = project
            .stack
            .as_ref()
            .expect("the caller checked that the project has a stack");
        let folder = self.worktree.folder.join(&project.folder);
        let mut files: Vec<PathBuf> = stack.compose.iter().map(|file| folder.join(file)).collect();
        let beside = files
            .first()
            .and_then(|first| first.parent())
            .map(Path::to_path_buf);
        let found = beside.and_then(|beside| {
            OVERRIDES
                .iter()
                .map(|name| beside.join(name))
                .find(|path| matches!(self.sys.metadata(path), Ok(Some(_))))
        });
        if let Some(found) = found
            && !files.contains(&found)
        {
            files.push(found);
        }
        StackSpec {
            project: project.name.clone(),
            name: self.names[&project.name].clone(),
            network: self.worktree.network.clone(),
            files,
            folder,
            profiles: stack.profiles.clone(),
            build: stack.build,
            variables: variables.clone(),
        }
    }

    /// Every profile of the stacks whose compose project is `name`, each once,
    /// in the order of their projects.
    fn shared_profiles(&self, name: &str) -> Vec<String> {
        let mut profiles: Vec<String> = Vec::new();
        for project in self.graph.projects() {
            let Some(stack) = &project.stack else {
                continue;
            };
            if self.names.get(&project.name).map(String::as_str) != Some(name) {
                continue;
            }
            for profile in &stack.profiles {
                if !profiles.contains(profile) {
                    profiles.push(profile.clone());
                }
            }
        }
        profiles
    }
}

/// The variables that give each port of each stack of `graph` to a task and
/// to compose: `UREPO_PORT_`, the project's name and the port's name in upper
/// case, and the compose project of each stack as `UREPO_STACK_` and the
/// project's name, so a task can read a service's logs or join its network.
/// The ports come from the worktree's block, in the order the stacks name
/// them.
///
/// # Errors
///
/// When ports cannot be assigned: more than 64 names, or two names that
/// export one variable.
///
/// # Panics
///
/// Never: a variable is `UREPO_PORT_` or `UREPO_STACK_` and upper-case letters, digits and `_`.
pub fn port_variables(graph: &Graph) -> Result<BTreeMap<VariableName, String>, Error> {
    let worktree = Worktree::of(graph.workspace());
    let mut variables: BTreeMap<String, String> = port_assignment::assign(graph, &worktree)?
        .map(|ports| ports.variables())
        .unwrap_or_default();
    for (project, name) in sharing::compose_projects(graph, &worktree) {
        variables.insert(naming::stack_variable(&project), name);
    }
    Ok(variables
        .into_iter()
        .map(|(name, value)| {
            let name = name
                .parse()
                .expect("a stack variable is letters, digits and `_`");
            (name, value)
        })
        .collect())
}

fn no_stack(target: Option<&str>) -> StackError {
    StackError::NoStack {
        target: target.unwrap_or(".").to_owned(),
    }
}

/// The error of the driver failing at `step` of the stack of `spec`.
fn failed(spec: &StackSpec, step: &'static str, source: DriverError) -> StackError {
    StackError::Driver {
        project: spec.project.clone(),
        step,
        source: Box::new(source),
    }
}

/// What compose's refusal at `step` says about the stack of `spec`, which is
/// the stack failing; any other failure of the driver is an error.
fn refused(
    spec: &StackSpec,
    step: &'static str,
    source: DriverError,
) -> Result<StackFailure, StackError> {
    match source {
        DriverError::Exited {
            command,
            status,
            output,
        } => Ok(StackFailure {
            project: spec.project.clone(),
            step: step.to_owned(),
            reason: format!("`{command}` {}", Exit { status }),
            output,
        }),
        other => Err(failed(spec, step, other)),
    }
}
