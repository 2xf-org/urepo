//! The stacks of one worktree: up, down, status and logs.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Component, Path, PathBuf};

use urepo_sys::{Exit, Sys};

use crate::error::Error;
use crate::graph::{Graph, GraphError};
use crate::model::{DryRun, Project, ProjectName, VariableName};
use crate::stack::commands::follow_ending::FollowEnding;
use crate::stack::commands::stack_down_view::StackDownView;
use crate::stack::commands::stack_logs_view::StackLogsView;
use crate::stack::commands::stack_status_view::StackStatusView;
use crate::stack::commands::stack_up_view::{StackFailure, StackUpView};
use crate::stack::ports::naming;
use crate::stack::ports::port_assignment::{self, Ports};
use crate::stack::selection;
use crate::stack::stack_driver::{
    DriverError, StackAction, StackDriver, StackObserver, StackSpec, Volumes,
};
use crate::stack::stack_error::StackError;
use crate::stack::worktree::Worktree;

/// The name of the extension that drives stacks.
const COMPOSE: &str = "compose";

/// The stacks of the workspace of a graph, in the worktree that holds it.
pub struct Stacks<'call> {
    sys: &'call dyn Sys,
    graph: &'call Graph,
    driver: &'call dyn StackDriver,
    worktree: Worktree,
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
        Ok(Self {
            sys,
            graph,
            driver,
            worktree: Worktree::of(graph.workspace()),
        })
    }

    /// The worktree whose stacks these are.
    #[must_use]
    pub fn worktree(&self) -> &Worktree {
        &self.worktree
    }

    /// `urepo stack up [target]`: starts the stacks of the selected projects
    /// and of the projects they require, transitively, with one compose call
    /// that reads all their files and profiles, so a service can depend on a
    /// service of another project's stack. A project without a `[stack]`
    /// table is skipped, though what it requires still starts. Without a
    /// target, the selection is the project that owns `current`, and what is
    /// inside it.
    ///
    /// Following the output is [`Stacks::follow`], which the command calls
    /// with [`StackUpView::projects`] once this returns. Compose refusing to
    /// start the stacks is the view's [`StackUpView::failure`].
    ///
    /// # Errors
    ///
    /// When the target selects nothing, no stack is among what it starts,
    /// projects require each other in a cycle, ports cannot be assigned,
    /// another program holds one of them, or the driver cannot run at all.
    pub async fn up(
        &self,
        target: Option<&str>,
        current: &Path,
        dry_run: DryRun,
    ) -> Result<StackUpView, Error> {
        let selected = self.graph.select_projects(target, current)?;
        let projects = self.covered(&selected, target)?;
        let ports = port_assignment::assign(self.graph, &self.worktree)?;
        let variables = ports.as_ref().map(Ports::variables).unwrap_or_default();
        let spec = self.spec(&projects, variables);
        let mut failure = None;
        if dry_run == DryRun::Off {
            if let Some(ports) = &ports {
                self.check_ports(&spec, ports).await?;
            }
            if let Err(source) = self.driver.up(self.sys, &spec).await {
                failure = Some(refused("start", source)?);
            }
        }
        Ok(StackUpView {
            v: 1,
            dry_run,
            worktree: self.worktree.clone(),
            block: ports.as_ref().map(|ports| ports.block),
            ports: ports.map(|ports| ports.assignments).unwrap_or_default(),
            projects: spec.projects.clone(),
            command: self.driver.command(&spec, StackAction::Up),
            failure,
            follow: self.driver.command(&spec, StackAction::Follow),
        })
    }

    /// `urepo stack down [target]`: stops the stacks of the projects the
    /// target selects and of the projects they require, or every stack of
    /// this worktree without a target, with one compose call. With
    /// [`Volumes::DeleteConfirmed`] the data of the stacks is deleted too.
    ///
    /// # Errors
    ///
    /// When the target selects nothing, no selected project has a stack, or
    /// compose refuses to stop them.
    pub async fn down(
        &self,
        target: Option<&str>,
        volumes: Volumes,
        dry_run: DryRun,
    ) -> Result<StackDownView, Error> {
        let selected = match target {
            Some(_) => self.graph.select_projects(target, Path::new(""))?,
            None => self.graph.projects().collect(),
        };
        let projects = self.covered(&selected, target)?;
        let spec = self.spec(&projects, self.port_variables()?);
        if dry_run == DryRun::Off {
            let down = self.driver.down(self.sys, &spec, volumes).await;
            down.map_err(|source| failed("stop", source))?;
        }
        Ok(StackDownView {
            v: 1,
            dry_run,
            worktree: self.worktree.clone(),
            volumes,
            projects: spec.projects.clone(),
            command: self.driver.command(&spec, StackAction::Down(volumes)),
        })
    }

    /// `urepo stack status`: the running services of the stacks of this
    /// worktree, with their health and the addresses they publish.
    ///
    /// # Errors
    ///
    /// When compose cannot list the services.
    pub async fn status(&self) -> Result<StackStatusView, Error> {
        let projects: Vec<&Project> = self
            .graph
            .projects()
            .filter(|project| project.stack.is_some())
            .collect();
        let services = if projects.is_empty() {
            Vec::new()
        } else {
            let spec = self.spec(&projects, self.port_variables()?);
            let listed = self.driver.services(self.sys, &spec).await;
            listed.map_err(|source| failed("list their services", source))?
        };
        Ok(StackStatusView {
            v: 1,
            worktree: self.worktree.clone(),
            services,
        })
    }

    /// Passes the output of the stacks of `projects` to `observer` until
    /// they end, or until the caller drops the future, and says how following
    /// them ended.
    ///
    /// # Errors
    ///
    /// When a project is unknown or has no stack, or the driver cannot run
    /// at all. Compose refusing to follow the stacks is the ending.
    pub async fn follow(
        &self,
        projects: &[ProjectName],
        observer: &dyn StackObserver,
    ) -> Result<FollowEnding, Error> {
        let mut found = Vec::with_capacity(projects.len());
        for name in projects {
            found.push(self.stack_project(name)?);
        }
        let spec = self.spec(&found, self.port_variables()?);
        self.follow_spec(&spec, observer).await
    }

    /// `urepo stack logs <project>`: follows the output of the stack of
    /// `project` and of the stacks it requires, and says how following
    /// ended.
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
        let projects = self.covered(&[found], Some(project))?;
        let spec = self.spec(&projects, self.port_variables()?);
        let ending = match dry_run {
            DryRun::Off => Some(self.follow_spec(&spec, observer).await?),
            DryRun::On => None,
        };
        Ok(StackLogsView {
            v: 1,
            dry_run,
            project: name,
            command: self.driver.command(&spec, StackAction::Follow),
            ending,
        })
    }

    /// Follows `spec` and converts compose refusal into a
    /// [`FollowEnding::Failed`].
    async fn follow_spec(
        &self,
        spec: &StackSpec,
        observer: &dyn StackObserver,
    ) -> Result<FollowEnding, Error> {
        let sink = move |chunk| observer.output(chunk);
        match self.driver.follow(self.sys, spec, &sink).await {
            Ok(()) => Ok(FollowEnding::Stopped),
            Err(source) => Ok(FollowEnding::Failed {
                reason: refused("follow their output", source)?.reason,
            }),
        }
    }

    /// `selected` and every project they require, transitively, each after
    /// what it requires, that has a stack.
    fn covered(
        &self,
        selected: &[&Project],
        target: Option<&str>,
    ) -> Result<Vec<&'call Project>, StackError> {
        let projects: Vec<&Project> = selection::closure(self.graph, selected)?
            .into_iter()
            .filter(|project| project.stack.is_some())
            .collect();
        if projects.is_empty() {
            return Err(no_stack(target));
        }
        Ok(projects)
    }

    /// The port variables of this worktree.
    fn port_variables(&self) -> Result<BTreeMap<String, String>, StackError> {
        Ok(port_assignment::assign(self.graph, &self.worktree)?
            .map(|ports| ports.variables())
            .unwrap_or_default())
    }

    /// Refuses to start `spec` when another program holds one of its ports.
    /// A port the worktree's running services publish is theirs already.
    async fn check_ports(&self, spec: &StackSpec, ports: &Ports) -> Result<(), StackError> {
        let published: BTreeSet<u16> = self
            .driver
            .services(self.sys, spec)
            .await
            .into_iter()
            .flatten()
            .flat_map(|service| service.addresses)
            .filter_map(|address| address.rsplit_once(':')?.1.parse().ok())
            .collect();
        let clash = ports.assignments.iter().find(|assignment| {
            spec.projects.contains(&assignment.project)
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

    /// What the driver needs to run the stacks of `projects` together: their
    /// compose files and profiles, each once, in order.
    fn spec(&self, projects: &[&Project], variables: BTreeMap<String, String>) -> StackSpec {
        let mut spec = StackSpec {
            projects: Vec::with_capacity(projects.len()),
            name: self.worktree.compose_project.clone(),
            folder: self.worktree.folder.clone(),
            files: Vec::new(),
            profiles: Vec::new(),
            build: false,
            variables,
        };
        for project in projects {
            let stack = project
                .stack
                .as_ref()
                .expect("the caller checked that the project has a stack");
            spec.projects.push(project.name.clone());
            for file in &stack.compose {
                let path = self
                    .worktree
                    .folder
                    .join(resolved(&project.folder.join(file)));
                if !spec.files.contains(&path) {
                    spec.files.push(path);
                }
            }
            for profile in &stack.profiles {
                if !spec.profiles.contains(profile) {
                    spec.profiles.push(profile.clone());
                }
            }
            spec.build |= stack.build;
        }
        spec
    }
}

/// The variables that give each port of each stack of `graph` to a task and
/// to compose: `UREPO_PORT_`, the project's name and the port's name in upper
/// case, and the worktree's compose project as `UREPO_STACK_` and the name
/// of each project with a stack, so a task can read a service's logs or join
/// its network. The ports come from the worktree's block, in the order the
/// stacks name them.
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
    for project in graph.projects().filter(|project| project.stack.is_some()) {
        variables.insert(
            naming::stack_variable(&project.name),
            worktree.compose_project.clone(),
        );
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

/// `path`, relative to the workspace root, with `.` and `..` resolved, so
/// that two stacks that name one file name it the same way.
fn resolved(path: &Path) -> PathBuf {
    let mut resolved = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir if resolved.file_name().is_some() => {
                resolved.pop();
            }
            other => resolved.push(other),
        }
    }
    resolved
}

fn no_stack(target: Option<&str>) -> StackError {
    StackError::NoStack {
        target: target.unwrap_or(".").to_owned(),
    }
}

/// The error of the driver failing at `step`.
fn failed(step: &'static str, source: DriverError) -> StackError {
    StackError::Driver {
        step,
        source: Box::new(source),
    }
}

/// What compose's refusal at `step` says, which is the stacks failing; any
/// other failure of the driver is an error.
fn refused(step: &'static str, source: DriverError) -> Result<StackFailure, StackError> {
    match source {
        DriverError::Exited {
            command,
            status,
            output,
        } => Ok(StackFailure {
            reason: format!("`{command}` {}", Exit { status }),
            output,
        }),
        other => Err(failed(step, other)),
    }
}
