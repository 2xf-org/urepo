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
    /// The commit must also be on `main`. With `force`, the second rule does
    /// not hold the deploy. When urepo cannot know that a rule holds, the
    /// deploy is refused.
    pub(crate) async fn check_rules(
        &self,
        project: &Project,
        index: usize,
        commit: &Commit,
        force: bool,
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
            return Err(self.not_on_main(project, index, commit));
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
        if index == 0 || force {
            return Ok(());
        }
        self.second_rule(project, index, commit).await
    }

    /// The second rule: the environment before the one at `index` runs
    /// `commit`, or ran it at some time. A build whose `verify` of the file
    /// failed there never counts as running there.
    pub(crate) async fn second_rule(
        &self,
        project: &Project,
        index: usize,
        commit: &Commit,
    ) -> Result<(), DeployError> {
        let environment = &self.config.environments[index].name;
        let before = &self.config.environments[index - 1].name;
        let record = self
            .extensions
            .forge
            .record(self.sys, &project.name, before)
            .await?;
        let of_commit = || {
            record
                .iter()
                .filter(|deployment| &deployment.build.commit == commit)
        };
        if of_commit().any(|deployment| deployment.state == DeployState::Succeeded) {
            return Ok(());
        }
        let verified = project
            .deploy
            .as_ref()
            .is_some_and(|deploy| !deploy.commands.verify.is_empty());
        if verified && of_commit().any(|deployment| deployment.state == DeployState::Failed) {
            Err(DeployError::Refused {
                project: project.name.clone(),
                environment: environment.clone(),
                commit: commit.short().to_owned(),
                rule: format!("its verify failed in {before}"),
                fix: format!("correct {}, and merge the fix", project.name),
            })
        } else {
            Err(self.never_ran(project, index, commit))
        }
    }

    /// The refusal of a commit that is not on `main`.
    pub(crate) fn not_on_main(
        &self,
        project: &Project,
        index: usize,
        commit: &Commit,
    ) -> DeployError {
        let environment = &self.config.environments[index].name;
        DeployError::Refused {
            project: project.name.clone(),
            environment: environment.clone(),
            commit: commit.short().to_owned(),
            rule: format!("{} is not on main", commit.short()),
            fix: format!(
                "merge it into main, and run urepo deploy {}@{environment}",
                project.name
            ),
        }
    }

    /// The refusal of the second rule: the environment before the one at
    /// `index` never ran `commit`.
    pub(crate) fn never_ran(
        &self,
        project: &Project,
        index: usize,
        commit: &Commit,
    ) -> DeployError {
        let environment = &self.config.environments[index].name;
        let before = &self.config.environments[index - 1].name;
        DeployError::Refused {
            project: project.name.clone(),
            environment: environment.clone(),
            commit: commit.short().to_owned(),
            rule: format!("{before} never ran it"),
            fix: format!(
                "urepo deploy {}@{before}, or urepo deploy {}@{environment} --commit {} --force \"the reason\"",
                project.name,
                project.name,
                commit.short()
            ),
        }
    }
}
