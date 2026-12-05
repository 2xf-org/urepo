//! What each environment runs.

use serde::Serialize;
use urepo_api::Commit;

use crate::deploy::deployer::Deployer;
use crate::deploy::error::DeployError;

/// What each environment runs of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Row {
    /// The project.
    pub project: String,
    /// One cell for each environment, in their order.
    pub cells: Vec<Cell>,
}

/// What one environment runs of one project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cell {
    /// The environment.
    pub environment: String,
    /// The commit of the build that it runs, or `None` when it runs no build
    /// of the project.
    pub commit: Option<Commit>,
    /// How many commits of `main` after that commit change the project, or a
    /// project that it needs.
    pub behind: usize,
    /// Whether the newest deploy after that commit failed.
    pub failed: bool,
}

impl Deployer<'_> {
    /// What each environment runs of each project that is deployed, by
    /// name.
    ///
    /// # Errors
    ///
    /// When the forge or git cannot answer.
    pub async fn status(&self) -> Result<Vec<Row>, DeployError> {
        let main = self.history.main().await?;
        let mut projects = self.deployed();
        projects.sort_by(|left, right| left.name.cmp(&right.name));
        let mut rows = Vec::with_capacity(projects.len());
        for project in projects {
            let mut cells = Vec::with_capacity(self.config.environments.len());
            for environment in &self.config.environments {
                let live = self.live(&project.name, &environment.name).await?;
                let behind = match live.commit() {
                    Some(commit) => self.changes(project, Some(commit), &main).await?.len(),
                    None => 0,
                };
                cells.push(Cell {
                    environment: environment.name.clone(),
                    commit: live.commit().cloned(),
                    behind,
                    failed: live.failed,
                });
            }
            rows.push(Row {
                project: project.name.clone(),
                cells,
            });
        }
        Ok(rows)
    }
}
