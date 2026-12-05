//! What each environment runs.

use futures::future;
use serde::Serialize;
use urepo_api::{Commit, Environment, Project};

use crate::deploy::deployer::Deployer;
use crate::deploy::error::DeployError;

/// What each environment runs of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The name of the project.
    pub project: String,
    /// One cell for each environment, in their order.
    pub cells: Vec<Cell>,
}

/// What one environment runs of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cell {
    /// The name of the environment.
    pub environment: String,
    /// The commit of the build that it runs, or `None` when it runs no build
    /// of the project.
    pub commit: Option<Commit>,
    /// How many commits of `main` after that commit change the project, or a
    /// project that it needs.
    pub behind: usize,
    /// Whether the newest deploy after that commit failed.
    pub failed: bool,
    /// Whether the newest deploy waits for an approval.
    pub waiting: bool,
    /// Why urepo cannot tell what the environment runs, with the fix, or
    /// `None` when it can.
    pub unknown: Option<String>,
}

impl Deployer<'_> {
    /// What each environment runs of each project that is deployed, by
    /// name. The cells are read together. A cell that the forge or git
    /// cannot answer is unknown, and the others still show.
    ///
    /// # Errors
    ///
    /// When git cannot give the newest commit of `main`.
    pub async fn status(&self) -> Result<Vec<Row>, DeployError> {
        let main = self.history.main().await?;
        let mut projects = self.deployed();
        projects.sort_by(|left, right| left.name.cmp(&right.name));
        let rows = projects.into_iter().map(|project| async {
            let cells = self.config.environments.iter().map(|environment| async {
                self.cell(project, environment, &main)
                    .await
                    .unwrap_or_else(|error| Cell {
                        environment: environment.name.clone(),
                        commit: None,
                        behind: 0,
                        failed: false,
                        waiting: false,
                        unknown: Some(error.to_string()),
                    })
            });
            Row {
                project: project.name.clone(),
                cells: future::join_all(cells).await,
            }
        });
        Ok(future::join_all(rows).await)
    }

    /// What `environment` runs of `project`, and how far behind `main` it is.
    async fn cell(
        &self,
        project: &Project,
        environment: &Environment,
        main: &Commit,
    ) -> Result<Cell, DeployError> {
        let live = self.live(&project.name, &environment.name).await?;
        let behind = match live.commit() {
            Some(commit) if !self.history.on_main(commit).await? => {
                return Err(DeployError::Behind {
                    project: project.name.clone(),
                    environment: environment.name.clone(),
                    commit: commit.short().to_owned(),
                });
            }
            Some(commit) => self.changes(project, Some(commit), main).await?.len(),
            None => 0,
        };
        Ok(Cell {
            environment: environment.name.clone(),
            commit: live.commit().cloned(),
            behind,
            failed: live.failed,
            waiting: live.waiting,
            unknown: None,
        })
    }
}
