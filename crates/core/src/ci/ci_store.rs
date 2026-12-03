//! Where the jobs of one workflow run leave what they did, their trail: the
//! folder `UREPO_CI_TRAIL` names, or else the prefix of the remote store that
//! the run's GitHub Actions event gives it.
//!
//! Every job of a run writes under `v1/ci/<run>/<attempt>/` of the trail,
//! with `<run>` and `<attempt>` from `GITHUB_RUN_ID` and
//! `GITHUB_RUN_ATTEMPT`:
//!
//! - `urepo ci jobs` writes `jobs.json`, the jobs it printed.
//! - `urepo ci run` writes `jobs/<job>.json` when its run ends, with the state
//!   and duration of every task, or the error that stopped it. `<job>` is the
//!   job's identifier percent-encoded, so `hub:e2e+ubuntu-latest` is
//!   `hub%3Ae2e%2Bubuntu-latest`, a name every file system and artifact
//!   takes.
//!
//! `urepo ci result` lists the folder of its run over every attempt, so a job
//! that a later attempt ran again reports its latest summary. Each object is
//! written once, with a conditional write.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use urepo_sys::Sys;

use crate::actions::{self, RunIdentity};
use crate::ci::ci_error::CiError;
use crate::error::Error;
use crate::model::TaskAddress;
use crate::run::TaskState;
use crate::store::{Disk, Objects, RemotePrefix, WorkspaceStore};

/// The variable that names a folder for the trail, in place of the remote
/// store.
const TRAIL: &str = "UREPO_CI_TRAIL";

/// Whether a command refuses a run in continuous integration that would
/// share nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unshared {
    /// `ci jobs` and `ci run`: refused under `GITHUB_ACTIONS` with a remote
    /// store, no prefix to write to and no `UREPO_CI_TRAIL`.
    Refused,
    /// `ci result`: `UREPO_CI_TRAIL`, or the remote store and a prefix to
    /// write to, are required.
    Required,
}

/// Where the jobs of a run keep their trail.
enum Trail<'store> {
    /// The folder `UREPO_CI_TRAIL` names.
    Folder(Disk<'store>),
    /// The prefix of the remote store this machine writes to.
    Store(Box<dyn Objects + 'store>),
}

/// The trail of a workflow run as the commands of the check workflow write
/// and read it, with the prefix of the run's event.
pub(crate) struct CiStore<'store> {
    trail: Option<Trail<'store>>,
    write: Option<RemotePrefix>,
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
    /// Opens the trail of this workflow run: the folder `UREPO_CI_TRAIL`
    /// names, relative to the current folder, or else the prefix of `store`
    /// this machine writes to. It enforces the sharing policy and reads the
    /// workflow run identity from `sys`.
    ///
    /// # Errors
    ///
    /// As `unshared` says, when the current folder cannot be read, and when
    /// a variable of the run is not a number.
    pub(crate) fn open(
        sys: &'store dyn Sys,
        store: &'store WorkspaceStore<'store>,
        unshared: Unshared,
    ) -> Result<Self, Error> {
        let write = store.write_prefix();
        let trail = match sys.variable(TRAIL).filter(|folder| !folder.is_empty()) {
            Some(folder) => {
                let root = sys.current_folder()?.join(folder);
                Some(Trail::Folder(Disk::new(sys, root)))
            }
            None => store
                .written_objects()
                .map(|objects| Trail::Store(Box::new(objects))),
        };
        let folder = matches!(trail, Some(Trail::Folder(_)));
        match unshared {
            Unshared::Refused => {
                if actions::running(sys) && store.has_remote() && write.is_none() && !folder {
                    return Err(CiError::NoWritePrefix.into());
                }
            }
            Unshared::Required => {
                if trail.is_none() {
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
        Ok(Self { trail, write, run })
    }

    /// The prefix of the run's event, whether or not the remote store is in
    /// use.
    pub(crate) const fn write(&self) -> Option<RemotePrefix> {
        self.write
    }

    /// Writes the plan of `urepo ci jobs`, when this machine keeps a trail in
    /// a workflow run.
    ///
    /// # Errors
    ///
    /// When the folder or the bucket refuses the write.
    pub(crate) async fn put_plan(&self, plan: &JobPlan) -> Result<(), Error> {
        self.put(|run| format!("{}jobs.json", run.folder()), plan)
            .await
    }

    /// Writes the summary of `urepo ci run`, when this machine keeps a trail
    /// in a workflow run.
    ///
    /// # Errors
    ///
    /// When the folder or the bucket refuses the write.
    pub(crate) async fn put_summary(&self, summary: &JobSummary) -> Result<(), Error> {
        self.put(
            |run| {
                format!(
                    "{}jobs/{}.json",
                    run.folder(),
                    urepo_sys::percent_encode(&summary.id)
                )
            },
            summary,
        )
        .await
    }

    async fn put(
        &self,
        name: impl FnOnce(RunIdentity) -> String,
        document: &impl Serialize,
    ) -> Result<(), Error> {
        let (Some(trail), Some(run)) = (&self.trail, self.run) else {
            return Ok(());
        };
        let bytes = serde_json::to_vec(document).expect("a document of this module is JSON");
        trail.objects().put_if_absent(&name(run), &bytes).await?;
        Ok(())
    }

    /// Everything the jobs of this run left in the trail. An object that
    /// cannot be parsed is left out, as if its job had written nothing.
    ///
    /// # Errors
    ///
    /// When the folder or the bucket cannot be listed or read.
    pub(crate) async fn trail(&self) -> Result<RunTrail, Error> {
        let (Some(trail), Some(run)) = (&self.trail, self.run) else {
            return Ok(RunTrail::default());
        };
        let objects = trail.objects();
        let base = format!("v1/ci/{}/", run.run);
        let mut latest: BTreeMap<String, (u64, JobSummary)> = BTreeMap::new();
        let mut found = RunTrail::default();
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
                    found.plans.push(plan);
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
        found.summaries = latest.into_values().map(|(_, summary)| summary).collect();
        Ok(found)
    }
}

impl Trail<'_> {
    fn objects(&self) -> &dyn Objects {
        match self {
            Self::Folder(disk) => disk,
            Self::Store(objects) => objects.as_ref(),
        }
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
    use std::path::Path;

    use urepo_sys::sim::{self, Bucket, World};

    use crate::model::StoreSettings;

    use super::*;

    /// A job identifier of each form, with `/`, `:` and `+`.
    const IDS: [&str; 3] = [
        "hub+ubuntu-latest",
        "hub/api:test+linux-8cpu",
        "hub:compat+ubuntu-latest+7c1e0d4a",
    ];

    fn summary(id: &str, state: TaskState) -> JobSummary {
        JobSummary {
            v: 1,
            id: id.to_owned(),
            tasks: vec![SummaryTask {
                task: "hub:build".parse().expect("an address"),
                state,
                milliseconds: Some(5),
            }],
            error: None,
        }
    }

    /// The trail of run 42 as attempt `attempt` reads it from the folder.
    fn read_trail(world: &mut World, attempt: &str) -> RunTrail {
        world.set_variable("GITHUB_RUN_ATTEMPT", attempt);
        world
            .run(async |sys| {
                let workspace = WorkspaceStore::open(sys, &StoreSettings::default(), "main")
                    .expect("workspace store");
                let store = CiStore::open(sys, &workspace, Unshared::Required).expect("ci store");
                store.trail().await.expect("read trail")
            })
            .finished()
            .expect("not killed")
    }

    fn states(trail: &RunTrail) -> Vec<(&str, TaskState)> {
        trail
            .summaries
            .iter()
            .map(|summary| (summary.id.as_str(), summary.tasks[0].state))
            .collect()
    }

    #[test]
    fn a_folder_trail_holds_the_plans_and_the_latest_summary_of_each_job() {
        sim::check(|world| {
            world.set_current_folder("/runner");
            world.set_variable("UREPO_CI_TRAIL", "temp/trail");
            world.set_variable("GITHUB_RUN_ID", "42");
            for (attempt, state) in [("1", TaskState::Failed), ("2", TaskState::Ran)] {
                world.set_variable("GITHUB_RUN_ATTEMPT", attempt);
                world
                    .run(async |sys| {
                        let workspace =
                            WorkspaceStore::open(sys, &StoreSettings::default(), "main")
                                .expect("workspace store");
                        let store =
                            CiStore::open(sys, &workspace, Unshared::Refused).expect("ci store");
                        if state == TaskState::Failed {
                            let jobs = IDS
                                .iter()
                                .map(|id| PlannedJob {
                                    id: (*id).to_owned(),
                                    stale: Vec::new(),
                                })
                                .collect();
                            store
                                .put_plan(&JobPlan { v: 1, jobs })
                                .await
                                .expect("put plan");
                            for id in IDS {
                                store.put_summary(&summary(id, state)).await.expect("put");
                            }
                        } else {
                            store
                                .put_summary(&summary(IDS[1], state))
                                .await
                                .expect("put");
                        }
                    })
                    .finished()
                    .expect("not killed");
            }
            let second = read_trail(world, "2");
            assert_eq!(second.plans.len(), 1);
            assert_eq!(
                states(&second),
                [
                    (IDS[0], TaskState::Failed),
                    (IDS[1], TaskState::Ran),
                    (IDS[2], TaskState::Failed),
                ]
            );
            let first = read_trail(world, "1");
            assert_eq!(
                states(&first),
                [
                    (IDS[0], TaskState::Failed),
                    (IDS[1], TaskState::Failed),
                    (IDS[2], TaskState::Failed),
                ]
            );
            let folder = Path::new("/runner/temp/trail/v1/ci/42");
            let mut names: Vec<String> = world
                .files()
                .paths()
                .filter_map(|path| path.strip_prefix(folder).ok())
                .map(|path| path.to_string_lossy().into_owned())
                .filter(|name| name.ends_with(".json"))
                .collect();
            names.sort();
            assert_eq!(
                names,
                [
                    "1/jobs.json",
                    "1/jobs/hub%2Bubuntu-latest.json",
                    "1/jobs/hub%2Fapi%3Atest%2Blinux-8cpu.json",
                    "1/jobs/hub%3Acompat%2Bubuntu-latest%2B7c1e0d4a.json",
                    "2/jobs/hub%2Fapi%3Atest%2Blinux-8cpu.json",
                ]
            );
            let decoded: Vec<String> = names[1..4]
                .iter()
                .map(|name| {
                    let file = name.trim_start_matches("1/jobs/").trim_end_matches(".json");
                    urepo_sys::percent_decode(file)
                })
                .collect();
            assert_eq!(decoded, IDS, "a file name reads back as its job");
        });
    }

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
        world.set_variable("GITHUB_ACTIONS", "true");
        world.set_variable("GITHUB_EVENT_NAME", "push");
        world.set_variable("GITHUB_REF", "refs/heads/main");
        world.set_variable("GITHUB_RUN_ID", "42");
        world.set_variable("GITHUB_RUN_ATTEMPT", "1");
        let settings = StoreSettings {
            remote: Some("s3://bucket".to_owned()),
            images: None,
            keep: StoreSettings::DEFAULT_KEEP,
        };
        let trail = world
            .run(async |sys| {
                let workspace =
                    WorkspaceStore::open(sys, &settings, "main").expect("workspace store");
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
