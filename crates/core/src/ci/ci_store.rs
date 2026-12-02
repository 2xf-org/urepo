//! Where the jobs of one workflow run leave what they did: the prefix of the
//! remote store that `UREPO_STORE_WRITE` names.
//!
//! Every job of a run writes under `v1/ci/<run>/<attempt>/` of that prefix,
//! with `<run>` and `<attempt>` from `GITHUB_RUN_ID` and
//! `GITHUB_RUN_ATTEMPT`:
//!
//! - `urepo ci jobs` writes `jobs.json`, the jobs it printed.
//! - `urepo ci run` writes `jobs/<job>.json` when its run ends, with the state
//!   and duration of every task, or the error that stopped it.
//!
//! `urepo ci result` lists the folder of its run over every attempt, so a job
//! that a later attempt ran again reports its latest summary. Each object is
//! written once, with the store's conditional write.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urepo_sys::Sys;

use crate::actions::{self, RunIdentity};
use crate::ci::ci_error::CiError;
use crate::error::Error;
use crate::model::TaskAddress;
use crate::run::TaskState;
use crate::store::{Objects, RemotePrefix, WorkspaceStore};

/// Whether a command refuses a run in continuous integration that would
/// share nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unshared {
    /// `ci jobs` and `ci run`: refused under `GITHUB_ACTIONS` with a remote
    /// store and no `UREPO_STORE_WRITE`.
    Refused,
    /// `ci result`: the remote store and `UREPO_STORE_WRITE` are required.
    Required,
}

/// The workspace store and run identity as the commands of the check workflow
/// write and read their job trail.
pub(crate) struct CiStore<'store> {
    store: &'store WorkspaceStore<'store>,
    run: Option<RunIdentity>,
}

/// What `urepo ci jobs` leaves: the jobs it printed, with their stale tasks.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct JobPlan {
    pub(crate) v: u32,
    pub(crate) jobs: Vec<PlannedJob>,
}

/// One job of a plan.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PlannedJob {
    pub(crate) id: String,
    /// The tasks that were stale when the plan was made.
    pub(crate) stale: Vec<TaskAddress>,
}

/// What `urepo ci run` leaves.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct JobSummary {
    pub(crate) v: u32,
    pub(crate) id: String,
    /// Every task of the run, in the order it settled.
    pub(crate) tasks: Vec<SummaryTask>,
    /// What stopped the run before its tasks settled.
    pub(crate) error: Option<String>,
}

/// One task of a summary.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SummaryTask {
    pub(crate) task: TaskAddress,
    pub(crate) state: TaskState,
    pub(crate) milliseconds: Option<u64>,
}

/// Everything the jobs of one run left, over every attempt.
#[derive(Debug, Default)]
pub(crate) struct RunTrail {
    /// The plans, oldest attempt first.
    pub(crate) plans: Vec<JobPlan>,
    /// The latest readable summary of each job, by identifier.
    pub(crate) summaries: Vec<JobSummary>,
}

impl<'store> CiStore<'store> {
    /// Opens the CI trail view over `store`, enforcing the sharing policy and
    /// reading the workflow run identity from `sys`.
    ///
    /// # Errors
    ///
    /// As `unshared` says, and when a variable of the run is not a number.
    pub(crate) fn open(
        sys: &dyn Sys,
        store: &'store WorkspaceStore<'store>,
        unshared: Unshared,
    ) -> Result<Self, Error> {
        let has_remote = store.has_remote();
        let write = store.write_prefix();
        match unshared {
            Unshared::Refused => {
                if actions::running(sys) && has_remote && write.is_none() {
                    return Err(CiError::StoreWriteUnset.into());
                }
            }
            Unshared::Required => {
                if !has_remote || write.is_none() {
                    return Err(CiError::NoSharedStore.into());
                }
            }
        }
        let run = actions::run_identity(sys).map_err(|error| CiError::RunVariable {
            name: error.name.to_owned(),
            value: error.value,
        })?;
        if unshared == Unshared::Required && run.is_none() {
            return Err(CiError::RunVariable {
                name: actions::RUN_ID.to_owned(),
                value: None,
            }
            .into());
        }
        Ok(Self { store, run })
    }

    /// The prefix this machine writes to.
    pub(crate) fn write(&self) -> Option<RemotePrefix> {
        self.store.write_prefix()
    }

    /// Writes the plan of `urepo ci jobs`, when this machine writes to a prefix
    /// in a workflow run.
    ///
    /// # Errors
    ///
    /// When the bucket refuses the write.
    pub(crate) async fn put_plan(&self, plan: &JobPlan) -> Result<(), Error> {
        self.put(|run| format!("{}jobs.json", run.folder()), plan)
            .await
    }

    /// Writes the summary of `urepo ci run`, when this machine writes to a
    /// prefix in a workflow run.
    ///
    /// # Errors
    ///
    /// When the bucket refuses the write.
    pub(crate) async fn put_summary(&self, summary: &JobSummary) -> Result<(), Error> {
        self.put(
            |run| format!("{}jobs/{}.json", run.folder(), summary.id),
            summary,
        )
        .await
    }

    async fn put(
        &self,
        name: impl FnOnce(RunIdentity) -> String,
        document: &impl Serialize,
    ) -> Result<(), Error> {
        let (Some(objects), Some(run)) = (self.store.written_objects(), self.run) else {
            return Ok(());
        };
        let bytes = serde_json::to_vec(document).expect("a document of this module is JSON");
        objects.put_if_absent(&name(run), &bytes).await?;
        Ok(())
    }

    /// Everything the jobs of this run left in the prefix this machine
    /// writes. An object that cannot be parsed is left out, as if its job
    /// had written nothing.
    ///
    /// # Errors
    ///
    /// When the bucket cannot be listed or read.
    pub(crate) async fn trail(&self) -> Result<RunTrail, Error> {
        let (Some(objects), Some(run)) = (self.store.written_objects(), self.run) else {
            return Ok(RunTrail::default());
        };
        let base = format!("v1/ci/{}/", run.run);
        let mut latest: BTreeMap<String, (u64, JobSummary)> = BTreeMap::new();
        let mut trail = RunTrail::default();
        for entry in objects.list(&base).await? {
            let Some((attempt, rest)) = entry.name[base.len()..].split_once('/') else {
                continue;
            };
            let Ok(attempt) = attempt.parse::<u64>() else {
                continue;
            };
            if attempt > run.attempt {
                continue;
            }
            let Some(bytes) = objects.get(&entry.name).await? else {
                continue;
            };
            if rest == "jobs.json" {
                if let Ok(plan) = serde_json::from_slice::<JobPlan>(&bytes)
                    && plan.v == 1
                {
                    trail.plans.push(plan);
                }
            } else if rest.starts_with("jobs/")
                && let Ok(summary) = serde_json::from_slice::<JobSummary>(&bytes)
                && summary.v == 1
            {
                let newer = latest
                    .get(&summary.id)
                    .is_none_or(|(earlier, _)| *earlier < attempt);
                if newer {
                    latest.insert(summary.id.clone(), (attempt, summary));
                }
            }
        }
        trail.summaries = latest.into_values().map(|(_, summary)| summary).collect();
        Ok(trail)
    }
}

impl RunIdentity {
    /// The folder of this attempt, ending in `/`.
    fn folder(self) -> String {
        format!("v1/ci/{}/{}/", self.run, self.attempt)
    }
}

#[cfg(test)]
mod tests {
    use urepo_sys::sim::{Bucket, World};

    use crate::model::StoreSettings;

    use super::*;

    #[test]
    fn trail_ignores_plans_and_summaries_of_another_version() {
        let base = "https://s3.test/bucket";
        let mut world = World::new(1);
        world.serve(
            base,
            Bucket::new(base)
                .allow_read("MAIN", "")
                .allow_write("MAIN", "trusted/"),
        );
        world.set_variable("AWS_ENDPOINT_URL", "https://s3.test");
        world.set_variable("AWS_ACCESS_KEY_ID", "MAIN");
        world.set_variable("AWS_SECRET_ACCESS_KEY", "SECRET");
        world.set_variable("UREPO_STORE_WRITE", "trusted");
        world.set_variable("GITHUB_RUN_ID", "42");
        world.set_variable("GITHUB_RUN_ATTEMPT", "1");
        let settings = StoreSettings {
            remote: Some("s3://bucket".to_owned()),
            images: None,
            keep: StoreSettings::DEFAULT_KEEP,
        };
        let trail = world
            .run(async |sys| {
                let workspace = WorkspaceStore::open(sys, &settings).expect("workspace store");
                let store = CiStore::open(sys, &workspace, Unshared::Required).expect("ci store");
                store
                    .put_plan(&JobPlan {
                        v: 2,
                        jobs: Vec::new(),
                    })
                    .await
                    .expect("put future plan");
                store
                    .put_summary(&JobSummary {
                        v: 2,
                        id: "future".to_owned(),
                        tasks: Vec::new(),
                        error: None,
                    })
                    .await
                    .expect("put future summary");
                store
                    .put_summary(&JobSummary {
                        v: 1,
                        id: "current".to_owned(),
                        tasks: Vec::new(),
                        error: None,
                    })
                    .await
                    .expect("put v1 summary");
                store.trail().await.expect("read trail")
            })
            .finished()
            .expect("not killed");
        assert!(trail.plans.is_empty());
        assert_eq!(trail.summaries.len(), 1);
        assert_eq!(trail.summaries[0].id, "current");
    }
}
