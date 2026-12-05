//! The two rules of a deploy.

use urepo_api::{Commit, DeployState, Mark, Project};

use crate::deploy::deployer::Deployer;
use crate::deploy::error::DeployError;
use crate::links;

impl Deployer<'_> {
    /// Checks that `commit` may go to the environment at `index` for
    /// `project`:
    ///
    /// 1. The checks of that commit passed, for the project and for each
    ///    project that it needs.
    /// 2. The environment before runs that commit, or ran it at some time.
    ///
    /// The commit must also be on `main`. When urepo cannot know that a rule
    /// holds, the deploy is refused.
    pub(crate) async fn check_rules(
        &self,
        project: &Project,
        index: usize,
        commit: &Commit,
    ) -> Result<(), DeployError> {
        let environment = &self.config.environments[index].name;
        let refused = |rule: String, fix: String| DeployError::Refused {
            project: project.name.clone(),
            environment: environment.clone(),
            commit: commit.short().to_owned(),
            rule,
            fix,
        };
        if !self.history.on_main(commit).await? {
            return Err(refused(
                format!("{} is not on main", commit.short()),
                "merge it to main".to_owned(),
            ));
        }
        let Some(marks) = self.extensions.forge.marks(self.sys, commit).await? else {
            return Err(DeployError::Unchecked {
                project: project.name.clone(),
                environment: environment.clone(),
                commit: commit.short().to_owned(),
            });
        };
        let by_name = links::by_name(self.projects);
        let mut checked = vec![project];
        checked.extend(links::needed(&by_name, project));
        for checked in checked {
            match marks.projects.get(&checked.name) {
                Some(Mark::Passed) => {}
                Some(Mark::Failed) => {
                    return Err(refused(
                        format!("the check of {} failed at {}", checked.name, commit.short()),
                        format!("correct {}, and merge the fix", checked.name),
                    ));
                }
                None => {
                    return Err(refused(
                        format!(
                            "the check of {} at {} did not run",
                            checked.name,
                            commit.short()
                        ),
                        format!("run the check of {} on main again", commit.short()),
                    ));
                }
            }
        }
        if index == 0 {
            return Ok(());
        }
        let before = &self.config.environments[index - 1].name;
        let ran = self
            .extensions
            .forge
            .record(self.sys, &project.name, before)
            .await?
            .iter()
            .any(|deployment| {
                &deployment.build.commit == commit && deployment.state == DeployState::Succeeded
            });
        if ran {
            Ok(())
        } else {
            Err(refused(
                format!("{before} never ran it"),
                format!(
                    "urepo deploy {}@{before}, or urepo deploy {}@{environment} --commit {} --force \"the reason\"",
                    project.name,
                    project.name,
                    commit.short()
                ),
            ))
        }
    }
}
