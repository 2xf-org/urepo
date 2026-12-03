//! The invariants of the remote store over many seeds: two writers of one
//! key leave one record, a kill or a lost reply at any step leaves a bucket
//! that readers can read, and no credential is shown.
//!
//! `UREPO_SEEDS=100000 cargo test --release -p urepo-core --test suite store::remote`
//! runs more seeds.

use std::sync::{Arc, Mutex};

use crate::support::store::{
    BASE, LAPTOP, MAIN, PULL_REQUEST, SECRET, TOKEN, assert_readable, bucket, bucket_of, carry,
    configure, key, keys, machine, open, open_at, settings, succeed,
};
use futures::future;
use urepo_core::Error;
use urepo_core::model::{
    PlatformScope, Size, StoreSettings, Supplier, Task, TaskName, VariableName,
};
use urepo_core::store::{Sharing, WorkspaceStore};
use urepo_sys::sim::{self, Chance, Faults, Kill, Outcome, World};
use urepo_sys::{Method, Request, Response, Timestamp};

/// A world of one machine of the main branch, which writes `trusted`.
fn main_branch(world: &mut World) {
    world.serve(BASE, bucket());
    configure(world, MAIN, Some("trusted"));
}

/// Looks `key(1)` up on a new laptop that reads the bucket of `world`.
fn laptop_finds(world: &mut World) -> bool {
    let mut laptop = machine(0, LAPTOP, None);
    carry(world, &mut laptop);
    laptop
        .run(async |sys| open(sys).lookup(&key(1)).await.expect("the bucket answers"))
        .finished()
        .expect("the run is not killed")
        .is_some()
}

#[test]
fn two_jobs_writing_one_key_leave_one_record() {
    sim::check(|world| {
        main_branch(world);
        world
            .run(async |sys| {
                let first = open_at(sys, "/home/first");
                let second = open_at(sys, "/home/second");
                let (first, second) = future::join(
                    succeed(&first, 1, "from the first job", Sharing::Shared),
                    succeed(&second, 1, "from the second job", Sharing::Shared),
                )
                .await;
                first.expect("the main branch writes trusted");
                second.expect("the main branch writes trusted");
            })
            .finished()
            .expect("the run is not killed");
        let bucket = bucket_of(world);
        assert_eq!(keys(bucket, "trusted/v1/records/").len(), 1);
        assert_readable(bucket);
        assert!(laptop_finds(world), "readers find the one record");
    });
}

#[test]
fn two_jobs_on_two_machines_leave_the_first_record() {
    let mut first = machine(1, MAIN, Some("trusted"));
    first
        .run(async |sys| succeed(&open(sys), 1, "first", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the main branch writes trusted");
    let record = keys(bucket_of(&mut first), "trusted/v1/records/");
    let before = bucket_of(&mut first)
        .object(&record[0])
        .expect("the record is there")
        .to_vec();

    let mut second = machine(2, MAIN, Some("trusted"));
    carry(&mut first, &mut second);
    second
        .run(async |sys| succeed(&open(sys), 1, "second", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("a later writer of a key does nothing, and that is success");
    let bucket = bucket_of(&mut second);
    assert_eq!(keys(bucket, "trusted/v1/records/"), record);
    assert_eq!(bucket.object(&record[0]), Some(before.as_slice()));
    assert_readable(bucket);
}

#[test]
fn a_kill_at_every_step_of_a_remote_write_leaves_the_bucket_readable() {
    let write = async |sys: &dyn urepo_sys::Sys| {
        let store = WorkspaceStore::open(sys, &settings(), "main")?;
        Ok::<_, Error>(succeed(&store, 1, "a log", Sharing::Shared).await?)
    };
    let mut complete = machine(7, MAIN, Some("trusted"));
    complete
        .run(write)
        .finished()
        .expect("the run is not killed")
        .unwrap();
    let steps = complete.trace().len();
    assert!(steps > 40, "a remote write takes many steps: {steps}");

    for step in 0..steps {
        let mut world = machine(7, MAIN, Some("trusted"));
        world.set_faults(Faults {
            kill: Kill::AtStep(step as u64),
            ..Faults::NONE
        });
        assert!(
            matches!(world.run(write), Outcome::Killed),
            "step {step} is a kill"
        );
        assert_readable(bucket_of(&mut world));
        assert!(
            keys(bucket_of(&mut world), "trusted/v1/records/").len() <= 1,
            "step {step}"
        );

        world.set_faults(Faults::NONE);
        world
            .run(write)
            .finished()
            .expect("the run is not killed")
            .unwrap_or_else(|error| panic!("the next run writes after a kill at {step}: {error}"));
        let bucket = bucket_of(&mut world);
        assert_eq!(keys(bucket, "trusted/v1/records/").len(), 1, "step {step}");
        assert_readable(bucket);
        assert!(laptop_finds(&mut world), "step {step}");
    }
}

#[test]
fn a_lost_reply_leaves_one_record_after_a_retry_or_the_next_run() {
    sim::check(|world| {
        main_branch(world);
        world.set_faults(Faults {
            reply: Chance::one_in(3),
            ..Faults::NONE
        });
        // The run may fail, when every attempt of a call met a fault.
        let _first = world
            .run(async |sys| succeed(&open(sys), 1, "a log", Sharing::Shared).await)
            .finished()
            .expect("only replies fail in this run");
        assert_readable(bucket_of(world));
        assert!(keys(bucket_of(world), "trusted/v1/records/").len() <= 1);

        world.set_faults(Faults::NONE);
        world
            .run(async |sys| succeed(&open(sys), 1, "a log", Sharing::Shared).await)
            .finished()
            .expect("the run is not killed")
            .expect("the next run writes");
        let bucket = bucket_of(world);
        assert_eq!(keys(bucket, "trusted/v1/records/").len(), 1);
        assert_readable(bucket);
        assert!(laptop_finds(world));
    });
}

#[test]
fn every_fault_at_once_never_breaks_the_bucket() {
    sim::check(|world| {
        main_branch(world);
        world.set_faults(Faults::all());
        for number in 1..=3 {
            let _outcome = world.run(async |sys| {
                if let Ok(store) = WorkspaceStore::open(sys, &settings(), "main") {
                    succeed(&store, number, "a log", Sharing::Shared).await.ok();
                    store.lookup(&key(number)).await.ok();
                }
            });
            assert_readable(bucket_of(world));
        }
    });
}

#[test]
fn no_credential_appears_in_a_request_an_error_or_a_view() {
    sim::check(|world| {
        main_branch(world);
        world.set_variable("AWS_ACCESS_KEY_ID", PULL_REQUEST);
        world.set_faults(Faults {
            reply: Chance::one_in(5),
            ..Faults::NONE
        });
        let shown = world
            .run(async |sys| {
                let mut shown = Vec::new();
                let store = open(sys);
                // The bucket refuses this write, as the credentials are a pull request's.
                if let Err(error) = succeed(&store, 1, "log", Sharing::Shared).await {
                    shown.push(format!("{error} {error:?}"));
                }
                if let Ok(view) = store.status(settings_keep()).await {
                    shown.push(serde_json::to_string(&view).expect("a view is JSON"));
                    shown.push(format!("{view:?}"));
                }
                if let Err(error) = store.remove(&key(1)).await {
                    shown.push(format!("{error} {error:?}"));
                }
                shown.extend(store.remote_problems().iter().map(ToString::to_string));
                shown
            })
            .finished()
            .expect("only replies fail in this run");
        let trace = world.trace();
        // The simulator prints what `Sys::variable` returns, as a test would
        // want to see its inputs; every other step must be free of them.
        let steps: Vec<&str> = trace
            .steps()
            .iter()
            .map(|step| step.text.as_str())
            .filter(|text| !text.starts_with("variable "))
            .collect();
        for secret in [SECRET, TOKEN, PULL_REQUEST, MAIN, LAPTOP] {
            for text in shown
                .iter()
                .map(String::as_str)
                .chain(steps.iter().copied())
            {
                assert!(!text.contains(secret), "{secret} appears in {text}");
            }
        }
    });
}

fn settings_keep() -> Size {
    StoreSettings::default().keep
}

#[test]
fn a_request_is_signed_for_s3_with_the_callers_key() {
    let seen: Arc<Mutex<Vec<Request>>> = Arc::default();
    let capture = Arc::clone(&seen);
    let mut world = World::new(1);
    configure(&mut world, MAIN, Some("trusted"));
    world.serve(BASE, move |request: &Request, _: Timestamp| {
        capture
            .lock()
            .expect("the test holds the lock briefly")
            .push(request.clone());
        let status = if request.method == Method::Put {
            200
        } else {
            404
        };
        Response {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        }
    });
    world
        .run(async |sys| succeed(&open(sys), 1, "a log", Sharing::Shared).await)
        .finished()
        .expect("the run is not killed")
        .expect("the service accepts every write");
    let seen = seen.lock().expect("the run is over");
    let header = |request: &Request, name: &str| {
        request
            .headers
            .iter()
            .find(|(header, _)| header == name)
            .map(|(_, value)| value.clone())
    };

    let get = &seen[0];
    assert_eq!(get.method, Method::Get);
    assert_eq!(
        header(get, "x-amz-date").as_deref(),
        Some("20260101T000000Z")
    );
    assert_eq!(
        header(get, "x-amz-content-sha256").as_deref(),
        Some("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855")
    );
    assert_eq!(header(get, "x-amz-security-token").as_deref(), Some(TOKEN));
    let authorization = header(get, "authorization").expect("the request is signed");
    let expected = format!(
        "AWS4-HMAC-SHA256 Credential={MAIN}/20260101/us-east-1/s3/aws4_request, \
         SignedHeaders=host;x-amz-content-sha256;x-amz-date;x-amz-security-token, Signature="
    );
    let signature = authorization
        .strip_prefix(&expected)
        .unwrap_or_else(|| panic!("the header has the wrong form: {authorization}"));
    assert!(
        signature.len() == 64 && signature.bytes().all(|byte| byte.is_ascii_hexdigit()),
        "{signature}"
    );

    let record = seen
        .iter()
        .find(|request| request.method == Method::Put && request.url.contains("/records/"))
        .expect("the record was written");
    assert_eq!(header(record, "if-none-match").as_deref(), Some("*"));
    assert!(
        seen.iter()
            .filter(|request| request.method == Method::Put)
            .all(|request| header(request, "if-none-match").as_deref() == Some("*")),
        "every upload is conditional"
    );
    let blob = seen
        .iter()
        .position(|request| request.method == Method::Put && request.url.contains("/blobs/"))
        .expect("the blobs were written");
    let record = seen
        .iter()
        .position(|request| request.method == Method::Put && request.url.contains("/records/"))
        .expect("the record was written");
    assert!(blob < record, "a record is written after its blobs");
}

#[test]
fn the_status_names_the_remote_the_prefixes_and_whether_it_answered() {
    let mut job = machine(1, PULL_REQUEST, Some("pr/1042"));
    let view = job
        .run(async |sys| open(sys).status(settings_keep()).await.unwrap())
        .finished()
        .expect("the run is not killed");
    let remote = view.remote.expect("the workspace has a remote");
    assert_eq!(remote.address, "s3://bucket");
    assert_eq!(remote.read, ["pr/1042", "trusted"]);
    assert_eq!(remote.write.as_deref(), Some("pr/1042"));
    assert!(remote.answered && remote.problem.is_none());

    let mut laptop = machine(2, LAPTOP, None);
    let view = laptop
        .run(async |sys| open(sys).status(settings_keep()).await.unwrap())
        .finished()
        .expect("the run is not killed");
    let remote = view.remote.expect("the workspace has a remote");
    assert_eq!(
        (remote.read, remote.write),
        (vec!["trusted".to_owned()], None)
    );
}

#[test]
fn the_status_of_a_bucket_that_does_not_answer_says_so() {
    let mut world = World::new(1);
    configure(&mut world, LAPTOP, None);
    let view = world
        .run(async |sys| open(sys).status(settings_keep()).await.unwrap())
        .finished()
        .expect("the run is not killed");
    let remote = view.remote.clone().expect("the workspace has a remote");
    assert!(!remote.answered);
    let problem = remote.problem.expect("it says why");
    assert!(problem.contains("no service answers"), "{problem}");
    let json = serde_json::to_string(&view).expect("a view is JSON");
    assert!(
        json.contains("\"remote\":{\"address\":\"s3://bucket\""),
        "{json}"
    );
}

#[test]
fn the_status_of_a_workspace_with_no_remote_has_none() {
    let mut world = World::new(1);
    let view = world
        .run(async |sys| {
            WorkspaceStore::open(sys, &StoreSettings::default(), "main")
                .unwrap()
                .status(settings_keep())
                .await
                .unwrap()
        })
        .finished()
        .expect("the run is not killed");
    assert_eq!(view.remote, None);
}

fn task(local: bool, secrets: &[&str]) -> Task {
    Task {
        name: "test".parse::<TaskName>().expect("a valid name"),
        run: vec!["true".to_owned()],
        description: None,
        after: Vec::new(),
        inputs: Vec::new(),
        outputs: Vec::new(),
        pass: Vec::new(),
        secrets: secrets
            .iter()
            .map(|name| name.parse::<VariableName>().expect("a valid name"))
            .collect(),
        ambient: Vec::new(),
        images: Vec::new(),
        cache: true,
        local,
        confirm: None,
        platform: PlatformScope::Host,
        runner: None,
        cpus: 1,
        exclusive: false,
        supplier: Supplier::Explicit,
    }
}

#[test]
fn a_task_with_local_or_secrets_is_never_shared() {
    assert_eq!(Sharing::of(&task(false, &[])), Sharing::Shared);
    assert_eq!(Sharing::of(&task(true, &[])), Sharing::Private);
    assert_eq!(Sharing::of(&task(false, &["API_TOKEN"])), Sharing::Private);
}
