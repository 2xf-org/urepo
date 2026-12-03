//! Two jobs polled together, as two machines sharing one bucket (§5.2,
//! Table 9): each key ends with one readable record.

use std::path::PathBuf;

use urepo_core::ci;
use urepo_core::run::{RunOutcome, Unobserved};
use urepo_core::store::{Disk, LocalStore, Record, WorkspaceStore};
use urepo_sys::sim::{self, World};

use crate::support::session;
use crate::support::store;
use crate::support::workflow::{self, Branch};
use crate::support::world;

/// Runs the jobs of Core and of Hub together, each with its own local store,
/// so that both may run `core:build`.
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
            ci::run(&first, "core+ubuntu-latest", &Unobserved),
            ci::run(&second, "hub+ubuntu-latest", &Unobserved),
        );
        Ok::<_, urepo_core::Error>((core?, hub?))
    });
    let (core, hub) = world::finished(outcome);
    assert_eq!(core.run.outcome, RunOutcome::Succeeded);
    assert_eq!(hub.run.outcome, RunOutcome::Succeeded);
}

#[test]
fn two_jobs_polled_together_leave_one_readable_record_per_key() {
    sim::check(|world| {
        *world = workflow::machine(world.seed(), Branch::PullRequest);
        race(world);
        let bucket = store::bucket_of(world);
        let names: Vec<String> = bucket
            .keys()
            .filter(|key| key.starts_with("pr/7/v1/records/"))
            .map(str::to_owned)
            .collect();
        assert_eq!(names.len(), 4, "core:build, core:test, hub:build, hub:test");
        for name in names {
            let record = Record::parse(bucket.object(&name).expect("listed"))
                .expect("every record in the bucket is whole");
            assert!(name.ends_with(&format!("{}.json", record.key.hex())));
            for hash in [record.outputs, record.log] {
                let blob = format!("pr/7/v1/blobs/{}/{}", &hash.hex()[..2], hash.hex());
                assert!(bucket.object(&blob).is_some(), "{name} names {blob}");
            }
        }
    });
}
