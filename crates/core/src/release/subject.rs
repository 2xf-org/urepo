//! A project in an environment it takes part in: what one release moves.

use std::path::PathBuf;

use crate::config::ReleaseFile;
use crate::graph::{Graph, GraphError};
use crate::model::{
    Environment, EnvironmentName, InstanceName, Project, ReleaseAddress, ReleaseTable,
};
use crate::release::contracts::contract_hashes;
use crate::release::release_error::ReleaseError;

/// A project and an environment it has a release table for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Subject<'graph> {
    /// The project.
    pub(crate) project: &'graph Project,
    /// The environment.
    pub(crate) environment: &'graph Environment,
    /// The project's release table for the environment.
    pub(crate) table: &'graph ReleaseTable,
}

impl<'graph> Subject<'graph> {
    /// The release `address` names.
    pub(crate) fn new(graph: &'graph Graph, address: &ReleaseAddress) -> Result<Self, GraphError> {
        let no_release = || GraphError::NoRelease {
            address: address.clone(),
        };
        let project = graph.project(&address.project).ok_or_else(no_release)?;
        let table = project
            .releases
            .get(&address.environment)
            .ok_or_else(no_release)?;
        let environment = graph
            .workspace()
            .environment(&address.environment)
            .ok_or_else(no_release)?;
        Ok(Self {
            project,
            environment,
            table,
        })
    }

    /// Every release of the workspace: each project in each environment it
    /// takes part in, by project and then in chain order.
    pub(crate) fn all(graph: &'graph Graph) -> Vec<Self> {
        graph
            .projects()
            .flat_map(|project| Self::of_project(graph, project))
            .collect()
    }

    /// The releases of one project, in chain order.
    pub(crate) fn of_project(graph: &'graph Graph, project: &'graph Project) -> Vec<Self> {
        graph
            .workspace()
            .environments
            .iter()
            .filter_map(|environment| {
                Some(Self {
                    project,
                    environment,
                    table: project.releases.get(&environment.name)?,
                })
            })
            .collect()
    }

    /// `project@environment`.
    pub(crate) fn address(&self) -> ReleaseAddress {
        ReleaseAddress {
            project: self.project.name.clone(),
            environment: self.environment.name.clone(),
        }
    }

    /// The environment the gate *after* compares with: the table's `after`,
    /// which replaces the environment's, so a project may skip one.
    pub(crate) fn preceding(&self) -> Option<&'graph EnvironmentName> {
        self.table.gates.after.as_ref()
    }

    /// The release of the same project in the preceding environment: `None`
    /// when the environment follows none, and the preceding environment's
    /// name as the error when the project takes no part in it.
    pub(crate) fn preceding_release(
        &self,
        graph: &'graph Graph,
    ) -> Option<Result<Self, &'graph EnvironmentName>> {
        let preceding = self.preceding()?;
        let Some(table) = self.project.releases.get(preceding) else {
            return Some(Err(preceding));
        };
        let environment = graph
            .workspace()
            .environment(preceding)
            .expect("the graph checks that `after` names an environment");
        Some(Ok(Self {
            project: self.project,
            environment,
            table,
        }))
    }

    /// The release file of the project in the environment, relative to the
    /// workspace root.
    pub(crate) fn file_path(&self) -> PathBuf {
        ReleaseFile::path(&self.environment.name, &self.project.name)
    }

    /// The environment name of the deployment records of one instance:
    /// `environment:project`, and `:instance` when the instance has a name.
    pub(crate) fn record_name(&self, instance: Option<&InstanceName>) -> String {
        match instance {
            Some(instance) => format!("{}:{}:{instance}", self.environment.name, self.project.name),
            None => format!("{}:{}", self.environment.name, self.project.name),
        }
    }

    /// The folders of the project, of every project it depends on, and of
    /// the files of every contract that binds it, relative to the workspace
    /// root: what a commit must change to matter to this release.
    pub(crate) fn folders(&self, graph: &Graph) -> Vec<PathBuf> {
        let mut folders = vec![self.project.folder.clone()];
        let dependencies = graph.dependencies(&self.project.name);
        for dependency in dependencies {
            if let Some(project) = graph.project(dependency) {
                folders.push(project.folder.clone());
            }
        }
        for contract in contract_hashes::binding(graph, &self.project.name) {
            folders.extend(contract_hashes::folders(contract));
        }
        folders
    }
}

/// The main branch feeding the environment chain: the `source` of the first
/// environment.
pub(crate) fn main_branch(graph: &Graph) -> Result<&str, ReleaseError> {
    graph
        .workspace()
        .environments
        .first()
        .and_then(|environment| environment.source.as_deref())
        .ok_or(ReleaseError::NoEnvironment)
}
