//! The scheduler over the shared store (§4.3, §4.5, §5.2): a result is
//! shared unless it is local, a laptop reuses what CI recorded, and the
//! canary removes a disagreeing record from the prefix it writes to.

use std::mem;
use std::path::Path;

use urepo_core::run::{CanaryVerdict, Confirmation, TaskRunRequest, TaskState};
use urepo_sys::sim::{Bucket, World};

use crate::support::cloud::{self, Recorder};
use crate::support::loaded::Loaded;
use crate::support::process;
use crate::support::store;
use crate::support::world::{self, ROOT};

const BASE: &str = "https://s3.test/bucket";
const MAIN: &str = "AKIAMAINBRANCH";
const LAPTOP: &str = "AKIALAPTOPREAD";

const ROOT_FILE: &str = r#"[workspace]
name    = "cloud"
urepo = "0.1.0"

[store]
remote = "s3://bucket"
"#;

const TASKS: &str = r#"[project]
name = "app"

[task.shared]
run     = "fake shared in=data.txt in=../undeclared.txt out=out/shared.txt"
inputs  = ["data.txt"]
outputs = ["out/shared.txt"]

[task.secret]
run     = "fake secret"
secrets = ["TOKEN"]

[task.private]
run   = "fake private"
local = true
"#;

/// A machine with the key `access_key_id` and, on the main branch, the push
/// that writes to `trusted`.
fn machine(seed: u64, access_key_id: &str, main: bool) -> World {
    let mut world = World::new(seed);
    world.serve(
        BASE,
        Bucket::new(BASE)
            .allow_read(MAIN, "")
            .allow_read(LAPTOP, "")
            .allow_write(MAIN, "trusted/"),
    );
    world.set_variable("AWS_ENDPOINT_URL", "https://s3.test");
    world.set_variable("AWS_ACCESS_KEY_ID", access_key_id);
    world.set_variable("AWS_SECRET_ACCESS_KEY", "SECRET");
    world.set_variable("TOKEN", "hunter2");
    if main {
        store::write_to(&mut world, "trusted");
    }
    world::write(
        &mut world,
        &[
            (".urepo/urepo.toml", ROOT_FILE),
            (".gitignore", "out/\n"),
            ("app/urepo.toml", TASKS),
            ("app/data.txt", "data\n"),
            ("undeclared.txt", "one\n"),
        ],
    );
    process::serve(&mut world);
    world
}

fn bucket(world: &mut World) -> &mut Bucket {
    world
        .service_mut::<Bucket>(BASE)
        .expect("the fixture is valid")
}

/// Whether the bucket holds a record under `trusted` whose name holds `hex`.
fn trusted_record(world: &mut World, hex: &str) -> bool {
    bucket(world)
        .keys()
        .any(|key| key.starts_with("trusted/") && key.contains("/records/") && key.contains(hex))
}

fn run_all(world: &mut World) -> urepo_core::run::TaskRunView {
    let recorder = Recorder::default();
    world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new()).await?;
            let store = loaded.store(sys)?;
            let tasks: Vec<_> = loaded.graph.task_addresses().cloned().collect();
            loaded
                .scheduler(&store)
                .run(sys, &tasks, &TaskRunRequest::default(), &recorder)
                .await
        })
        .finished()
        .expect("the run is not killed")
        .expect("the fixture is valid")
}

#[test]
fn only_a_result_that_may_be_shared_reaches_the_bucket() {
    let mut world = machine(1, MAIN, true);
    let view = run_all(&mut world);
    for (task, shared) in [
        ("app:shared", true),
        ("app:secret", false),
        ("app:private", false),
    ] {
        let report = cloud::report(&view, task);
        assert_eq!(report.local, !shared, "{task}");
        let hex = report.key.unwrap().hex();
        assert_eq!(trusted_record(&mut world, &hex), shared, "{task}");
    }
}

#[test]
fn a_laptop_reuses_what_the_main_branch_recorded() {
    let mut main = machine(2, MAIN, true);
    run_all(&mut main);
    let mut laptop = machine(3, LAPTOP, false);
    let objects = mem::replace(bucket(&mut main), Bucket::new(BASE));
    *bucket(&mut laptop) = objects;
    let view = run_all(&mut laptop);
    let states = cloud::states(&view);
    assert_eq!(states["app:shared"], TaskState::Current);
    assert_eq!(states["app:secret"], TaskState::Ran);
    assert_eq!(states["app:private"], TaskState::Ran);
    assert!(
        view.remote_problems.is_empty(),
        "{:?}",
        view.remote_problems
    );
}

#[test]
fn the_canary_removes_a_disagreeing_record_from_the_bucket() {
    let mut world = machine(4, MAIN, true);
    let first = run_all(&mut world);
    let hex = cloud::report(&first, "app:shared").key.unwrap().hex();
    world
        .files_mut()
        .remove(Path::new(ROOT).join(".urepo/local"));
    world.files_mut().remove("/home/user/.urepo/store");
    world::write(&mut world, &[("undeclared.txt", "two\n")]);
    let recorder = Recorder::default();
    let view = world
        .run(async |sys| {
            let loaded = Loaded::new(sys, Vec::new()).await?;
            let store = loaded.store(sys)?;
            loaded
                .scheduler(&store)
                .ci_canary(sys, Confirmation::Ask, &recorder)
                .await
        })
        .finished()
        .unwrap()
        .unwrap();
    let shared = view
        .tasks
        .iter()
        .find(|report| report.task.to_string() == "app:shared")
        .unwrap();
    assert_eq!(shared.verdict, CanaryVerdict::OutputsDiffer);
    assert!(!trusted_record(&mut world, &hex));
}
