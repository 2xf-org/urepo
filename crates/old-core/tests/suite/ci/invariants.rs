//! Two jobs polled together, as two machines on the main branch sharing one
//! bucket: each key ends with one readable record.

use std::path::PathBuf;

use urepo_old_core::ci;
use urepo_old_core::run::{RunOutcome, Unobserved};
use urepo_old_core::store::{Disk, LocalStore, Record, WorkspaceStore};
use urepo_sys::sim::{self, World};

use crate::support::session;
use crate::support::store::{self, Job};
use crate::support::workflow;
use crate::support::world;

/// Runs the job of `ubuntu-latest` on two machines together, each with its
/// own local store, so that both may run every task.
fn race(world: &mut World) {
    let outcome = world.run(async |sys| {
        let settings = session::empty(sys).configuration()?.workspace().store;
        let first = WorkspaceStore::new(
            sys,
            LocalStore::new(Disk::new(sys, PathBuf::from("/machine-a/store"))),
            &settings,
            "main",
        )?;
        let second = WorkspaceStore::new(
            sys,
            LocalStore::new(Disk::new(sys, PathBuf::from("/machine-b/store"))),
            &settings,
            "main",
        )?;
        let first = session::empty(sys).with_store(first);
        let second = session::empty(sys).with_store(second);
        let (core, hub) = futures::join!(
            ci::run(&first, "ubuntu-latest", "hub", &Unobserved),
            ci::run(&second, "ubuntu-latest", "hub", &Unobserved),
        );
        Ok::<_, urepo_old_core::Error>((core?, hub?))
    });
    let (core, hub) = world::finished(outcome);
    assert_eq!(core.run.outcome, RunOutcome::Succeeded);
    assert_eq!(hub.run.outcome, RunOutcome::Succeeded);
}

#[test]
fn two_jobs_polled_together_leave_one_readable_record_per_key() {
    sim::check(|world| {
        *world = workflow::machine(world.seed(), Job::Main);
        race(world);
        let bucket = store::bucket_of(world);
        let names: Vec<String> = bucket
            .keys()
            .filter(|key| key.starts_with("trusted/v1/records/"))
            .map(str::to_owned)
            .collect();
        assert_eq!(
            names.len(),
            3,
            "the build of core and the build and test of hub"
        );
        for name in names {
            let record = Record::parse(bucket.object(&name).expect("listed"))
                .expect("every record in the bucket is whole");
            assert!(name.ends_with(&format!("{}.json", record.key.hex())));
            for hash in [record.outputs, record.log] {
                let blob = format!("trusted/v1/blobs/{}/{}", &hash.hex()[..2], hash.hex());
                assert!(bucket.object(&blob).is_some(), "{name} names {blob}");
            }
        }
    });
}
